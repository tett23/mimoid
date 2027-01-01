{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE ExistentialQuantification #-}
-- Software Transactional Memory (root ADR 0251).
-- Implemented with read/write logs validated against a global clock (NOrec-style).
module GHC.Internal.STM
  ( STM
  , TVar
  , atomically
  , retry
  , orElse
  , check
  , throwSTM
  , catchSTM
  , newTVar
  , newTVarIO
  , readTVar
  , readTVarIO
  , writeTVar
  , modifyTVar
  , modifyTVar'
  , stateTVar
  , swapTVar
  , registerDelay
  , unsafeIOToSTM
  , BlockedIndefinitelyOnSTM (..)
  ) where

import Control.Applicative (Alternative (..))
import Control.Monad (MonadPlus (..))
import Control.Monad.Fix (MonadFix (..))
import Data.IntMap.Strict (IntMap)
import qualified Data.IntMap.Strict as IM
import Data.IORef (IORef, newIORef, readIORef, writeIORef)
import GHC.Internal.Conc (ThreadId, forkIO, threadDelay, without)
import GHC.Internal.Exception
  ( BlockedIndefinitelyOnSTM (..)
  , ErrorCall (..)
  , Exception (..)
  , SomeException (..)
  , prim'catch
  , prim'holdTurn
  , prim'maskWith
  , prim'restoreMask
  , prim'throwIO
  , prim'threadGetExcAsync
  , prim'threadRaisePending
  , prim'threadSetExcAsync
  , throwIO
  )
import System.IO.Unsafe (unsafePerformIO)

prim'sameObject :: a -> b -> Bool
prim'unsafeCoerce :: a -> b
prim'threadSelf :: IO Int
prim'threadPark :: IO Int
prim'threadUnpark :: Int -> IO Int

-- Types ---------------------------------------------------------------------------------

newtype STM a = Prim'STM (Tx -> IO a)

data TVar a = Prim'TVar !Int (IORef a) (IORef [Waiter])

instance Eq (TVar a) where
  Prim'TVar a _ _ == Prim'TVar b _ _ = a == b

data ReadEntry = forall a. ReadEntry (TVar a) a
data WriteEntry = forall a. WriteEntry (TVar a) a

data Waiter = Waiter !Int (IORef Bool)

data Tx = Tx
  { txReads  :: IORef (IntMap ReadEntry)
  , txWrites :: IORef (IntMap WriteEntry)
  , txClock  :: IORef Int
  }

data Prim'Retry = Prim'Retry

instance Show Prim'Retry where
  showsPrec _ _ = showString "Prim'Retry"

instance Exception Prim'Retry

data Prim'Restart = Prim'Restart

instance Show Prim'Restart where
  showsPrec _ _ = showString "Prim'Restart"

instance Exception Prim'Restart

-- Global state --------------------------------------------------------------------------

{-# NOINLINE stmClock #-}
stmClock :: IORef Int
stmClock = unsafePerformIO (newIORef 0)

{-# NOINLINE stmNextId #-}
stmNextId :: IORef Int
stmNextId = unsafePerformIO (newIORef 0)

{-# NOINLINE stmActive #-}
stmActive :: IORef [Int]
stmActive = unsafePerformIO (newIORef [])

freshId :: IO Int
freshId = prim'holdTurn $ do
  !n <- readIORef stmNextId
  let !next = n + 1
  writeIORef stmNextId next
  return next

-- Instances -----------------------------------------------------------------------------

instance Functor STM where
  fmap f (Prim'STM g) = Prim'STM (\tx -> fmap f (g tx))

instance Applicative STM where
  pure x = Prim'STM (\_ -> return x)
  Prim'STM f <*> Prim'STM x = Prim'STM (\tx -> do
    g <- f tx
    v <- x tx
    return (g v))

instance Monad STM where
  return = pure
  Prim'STM f >>= k = Prim'STM (\tx -> do
    a <- f tx
    let Prim'STM g = k a
    g tx)

instance Alternative STM where
  empty = retry
  (<|>) = orElse

instance MonadPlus STM where
  mzero = retry
  mplus = orElse

instance MonadFix STM where
  mfix f = Prim'STM (\tx -> mfix (\a -> let Prim'STM g = f a in g tx))

instance Semigroup a => Semigroup (STM a) where
  a <> b = do
    x <- a
    y <- b
    return (x <> y)

instance Monoid a => Monoid (STM a) where
  mempty = return mempty

-- Helpers -------------------------------------------------------------------------------

-- The list of the threads is evaluated to its end, and used only by the thread that holds the turn.
-- Else that thread could wait for a part that another one evaluates, and give the turn away.
addActive :: Int -> IO ()
addActive me = do
  xs <- readIORef stmActive
  let !ys = me : xs
  writeIORef stmActive ys

removeActive :: Int -> IO ()
removeActive me = do
  xs <- readIORef stmActive
  let !ys = without (== me) xs
  writeIORef stmActive ys

validateEntries :: [ReadEntry] -> IO Bool
validateEntries [] = return True
validateEntries (ReadEntry (Prim'TVar _ ref _) old : rest) = do
  cur <- readIORef ref
  if prim'sameObject cur old
    then validateEntries rest
    else return False

applyWrites :: [WriteEntry] -> IO [Waiter]
applyWrites [] = return []
applyWrites (WriteEntry (Prim'TVar _ ref wref) val : rest) = do
  writeIORef ref val
  ws <- readIORef wref
  writeIORef wref []
  more <- applyWrites rest
  return (ws ++ more)

wakeWaiters :: [Waiter] -> IO ()
wakeWaiters [] = return ()
wakeWaiters (Waiter tid flag : rest) = do
  done <- readIORef flag
  if done
    then wakeWaiters rest
    else do
      writeIORef flag True
      _ <- prim'threadUnpark tid
      wakeWaiters rest

addWaiterToAll :: Waiter -> [ReadEntry] -> IO ()
addWaiterToAll _ [] = return ()
addWaiterToAll w (ReadEntry (Prim'TVar _ _ wref) _ : rest) = do
  ws <- readIORef wref
  let !ws' = w : ws
  writeIORef wref ws'
  addWaiterToAll w rest

removeWaiterFromAll :: IORef Bool -> [ReadEntry] -> IO ()
removeWaiterFromAll _ [] = return ()
removeWaiterFromAll flag (ReadEntry (Prim'TVar _ _ wref) _ : rest) = do
  ws <- readIORef wref
  let !ws' = filter (\(Waiter _ f) -> not (prim'sameObject f flag)) ws
  writeIORef wref ws'
  removeWaiterFromAll flag rest

-- TVar operations -----------------------------------------------------------------------

newTVar :: a -> STM (TVar a)
newTVar v = Prim'STM (\_ -> newTVarIO v)

newTVarIO :: a -> IO (TVar a)
newTVarIO v = do
  !ident <- freshId
  ref <- newIORef v
  wref <- newIORef []
  return (Prim'TVar ident ref wref)

readTVarIO :: TVar a -> IO a
readTVarIO (Prim'TVar _ ref _) = readIORef ref

readTVar :: TVar a -> STM a
readTVar tv@(Prim'TVar ident ref _) = Prim'STM $ \tx -> do
  ws <- readIORef (txWrites tx)
  case IM.lookup ident ws of
    Just (WriteEntry _ v) -> return (prim'unsafeCoerce v)
    Nothing -> do
      rs <- readIORef (txReads tx)
      case IM.lookup ident rs of
        Just (ReadEntry _ v) -> return (prim'unsafeCoerce v)
        Nothing -> do
          let entries = IM.elems rs
          let !entryCount = length entries
          _ <- return entryCount
          outcome <- prim'holdTurn $ do
            !now <- readIORef stmClock
            !seen <- readIORef (txClock tx)
            ok <- if now /= seen
              then validateEntries entries
              else return True
            if not ok
              then return Nothing
              else do
                writeIORef (txClock tx) now
                cur <- readIORef ref
                let !rs' = IM.insert ident (ReadEntry tv cur) rs
                writeIORef (txReads tx) rs'
                return (Just cur)
          case outcome of
            Nothing -> prim'throwIO (toException Prim'Restart)
            Just v -> return v

writeTVar :: TVar a -> a -> STM ()
writeTVar tv@(Prim'TVar ident _ _) v = Prim'STM $ \tx -> do
  ws <- readIORef (txWrites tx)
  let !ws' = IM.insert ident (WriteEntry tv v) ws
  writeIORef (txWrites tx) ws'

modifyTVar :: TVar a -> (a -> a) -> STM ()
modifyTVar tv f = do
  x <- readTVar tv
  writeTVar tv (f x)

modifyTVar' :: TVar a -> (a -> a) -> STM ()
modifyTVar' tv f = do
  x <- readTVar tv
  let !y = f x
  writeTVar tv y

stateTVar :: TVar s -> (s -> (a, s)) -> STM a
stateTVar tv f = do
  s <- readTVar tv
  let (a, s') = f s
  writeTVar tv s'
  return a

swapTVar :: TVar a -> a -> STM a
swapTVar tv new = do
  old <- readTVar tv
  writeTVar tv new
  return old

-- Combinators ---------------------------------------------------------------------------

retry :: STM a
retry = Prim'STM (\_ -> prim'throwIO (toException Prim'Retry))

check :: Bool -> STM ()
check b = if b then return () else retry

throwSTM :: Exception e => e -> STM a
throwSTM e = Prim'STM (\_ -> throwIO e)

orElse :: STM a -> STM a -> STM a
orElse (Prim'STM a) (Prim'STM b) = Prim'STM $ \tx -> do
  wsSnap <- readIORef (txWrites tx)
  prim'catch (a tx) $ \se -> do
    isAsync <- prim'threadGetExcAsync
    case (isAsync == 0, fromException se) of
      (True, Just Prim'Retry) -> do
        writeIORef (txWrites tx) wsSnap
        b tx
      _ -> prim'throwIO se

catchSTM :: Exception e => STM a -> (e -> STM a) -> STM a
catchSTM (Prim'STM a) h = Prim'STM $ \tx -> do
  wsSnap <- readIORef (txWrites tx)
  prim'catch (a tx) $ \se -> do
    isAsync <- prim'threadGetExcAsync
    if isAsync /= 0
      then prim'throwIO se
      else case fromException se :: Maybe Prim'Retry of
        Just _ -> prim'throwIO se
        Nothing -> case fromException se :: Maybe Prim'Restart of
          Just _ -> prim'throwIO se
          Nothing -> case fromException se of
            Just e -> do
              _ <- prim'threadSetExcAsync 0
              writeIORef (txWrites tx) wsSnap
              let Prim'STM g = h e
              g tx
            Nothing -> prim'throwIO se

unsafeIOToSTM :: IO a -> STM a
unsafeIOToSTM io = Prim'STM (\_ -> io)

-- Execution -----------------------------------------------------------------------------

atomically :: STM a -> IO a
atomically (Prim'STM action) = do
  !me <- prim'threadSelf
  nested <- prim'holdTurn (readIORef stmActive >>= \active -> return $! me `elem` active)
  if nested
    then throwIO (ErrorCall "Control.Concurrent.STM.atomically was nested")
    else loop me
  where
    loop me = do
      !startClock <- readIORef stmClock
      rRef <- newIORef IM.empty
      wRef <- newIORef IM.empty
      cRef <- newIORef startClock
      let tx = Tx rRef wRef cRef
      prim'holdTurn (addActive me)
      res <- prim'catch (do
        v <- action tx
        return (Right v))
        (\se -> return (Left se))
      case res of
        Right v -> do
          ws <- readIORef wRef
          if IM.null ws
            then do
              prim'holdTurn (removeActive me)
              return v
            else do
              rs <- readIORef rRef
              let rentries = IM.elems rs
              let wentries = IM.elems ws
              !_ <- return (length rentries + length wentries)
              committed <- prim'holdTurn $ do
                ok <- validateEntries rentries
                if not ok
                  then do
                    removeActive me
                    return False
                  else do
                    waiters <- applyWrites wentries
                    !now <- readIORef stmClock
                    let !nextClock = now + 1
                    writeIORef stmClock nextClock
                    removeActive me
                    wakeWaiters waiters
                    return True
              if committed
                then return v
                else loop me
        Left se -> do
          isAsync <- prim'threadGetExcAsync
          if isAsync /= 0
            then do
              prim'holdTurn (removeActive me)
              prim'throwIO se
            else case fromException se :: Maybe Prim'Restart of
              Just _ -> do
                prim'holdTurn (removeActive me)
                loop me
              Nothing -> case fromException se :: Maybe Prim'Retry of
                Just _ -> do
                  prim'holdTurn (removeActive me)
                  rs <- readIORef rRef
                  let rentries = IM.elems rs
                  if null rentries
                    then throwIO BlockedIndefinitelyOnSTM
                    else do
                      flag <- newIORef False
                      let waiter = Waiter me flag
                      shouldWait <- prim'holdTurn $ do
                        ok <- validateEntries rentries
                        if not ok
                          then return False
                          else do
                            addWaiterToAll waiter rentries
                            return True
                      if not shouldWait
                        then loop me
                        else parkLoop me flag rentries
                Nothing -> do
                  prim'holdTurn (removeActive me)
                  prim'throwIO se

    parkLoop me flag rentries = do
      rc <- prim'threadPark
      if rc == (0 - 4)
        then do
          prim'holdTurn (removeWaiterFromAll flag rentries)
          _ <- prim'threadRaisePending 1
          loop me
        else if rc < 0
          then do
            prim'holdTurn (removeWaiterFromAll flag rentries)
            throwIO BlockedIndefinitelyOnSTM
          else do
            woken <- readIORef flag
            if woken
              then do
                prim'holdTurn (removeWaiterFromAll flag rentries)
                loop me
              else parkLoop me flag rentries

-- Only the transaction itself can be stopped, so that an exception leaves no mark behind.
atomically'masked :: STM a -> IO a
atomically'masked (Prim'STM action) =
  prim'maskWith 1 (\prev -> atomically (Prim'STM (\tx -> prim'restoreMask prev (action tx))))

-- registerDelay -------------------------------------------------------------------------

registerDelay :: Int -> IO (TVar Bool)
registerDelay us = do
  tv <- newTVarIO False
  _ <- forkIO (threadDelay us >> atomically (writeTVar tv True))
  return tv
