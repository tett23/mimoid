{-# LANGUAGE BangPatterns, ExistentialQuantification #-}
-- Software transactional memory (ADR 0251). A transaction keeps what it reads and writes to
-- itself, and compares what it read with the variables before it writes to them.
--
-- Another thread gets the turn only when a value is needed that it evaluates, or in `park`
-- (`GHC.Internal.Conc`). So the functions here evaluate everything that they need before they
-- read a reference that they write back, except the values of the variables, which they leave
-- alone.
module GHC.Internal.STM
  ( STM
  , TVar
  , atomically
  , retry
  , orElse
  , throwSTM
  , catchSTM
  , newTVar
  , newTVarIO
  , readTVar
  , readTVarIO
  , writeTVar
  , registerDelay
  , unsafeIOToSTM
  ) where

import Control.Monad.Fix (MonadFix (..))
import Data.IORef
import Data.IntMap.Internal (IntMap)
import qualified Data.IntMap.Internal as M
import GHC.Internal.Base (Alternative (..), MonadPlus)
import GHC.Internal.Conc (BlockedIndefinitelyOnSTM (..), forkIO, threadDelay)
import GHC.Internal.Exception
import System.IO.Unsafe (unsafePerformIO)

prim'threadSelf :: IO Int
prim'threadPark :: IO Int
prim'threadUnpark :: Int -> IO Int
-- Whether the two are the same object. It does not evaluate them.
prim'sameObject :: a -> a -> Bool
prim'unsafeCoerce :: a -> b

newtype STM a = Prim'STM (Tx -> IO a)

-- The number, the value, and the threads that wait for another value, by their ticket.
data TVar a = Prim'TVar !Int !(IORef a) !(IORef (IntMap Waiter))

-- Two variables with one number are the same, so they have one type.
instance Eq (TVar a) where
  Prim'TVar a _ _ == Prim'TVar b _ _ = a == b

data Tx = Tx
  { txReads :: !(IORef (IntMap ReadEntry))
  , txWrites :: !(IORef (IntMap WriteEntry))
  -- The clock at which all that was read was the value of its variable.
  , txClock :: !(IORef Int)
  }

data ReadEntry = forall a. ReadEntry !(TVar a) a

data WriteEntry = forall a. WriteEntry !(TVar a) a

-- The number of the thread, and whether it was woken.
data Waiter = Waiter !Int !(IORef Bool)

-- What a transaction throws to leave its body. A handler of the program never gets it.
data Control = Retry | Restart

instance Show Control where
  showsPrec _ _ = showString "STM"

instance Exception Control

-- The state of all transactions ----------------------------------------------------------

-- The number of the next variable.
{-# NOINLINE nextVar #-}
nextVar :: IORef Int
nextVar = unsafePerformIO (newIORef 0)

-- The ticket of the next thread that waits.
{-# NOINLINE nextTicket #-}
nextTicket :: IORef Int
nextTicket = unsafePerformIO (newIORef 0)

-- The number of transactions that wrote.
{-# NOINLINE clock #-}
clock :: IORef Int
clock = unsafePerformIO (newIORef 0)

-- The threads that are in a transaction.
{-# NOINLINE running #-}
running :: IORef (IntMap ())
running = unsafePerformIO (newIORef M.empty)

-- Returns the number, and adds one to it.
next :: IORef Int -> IO Int
next r = do
  !n <- readIORef r
  set r (n + 1)
  return n

-- Writes a value that is evaluated first.
set :: IORef a -> a -> IO ()
set r !x = writeIORef r x

-- Variables ------------------------------------------------------------------------------

newTVarIO :: a -> IO (TVar a)
newTVarIO x = do
  !n <- next nextVar
  value <- newIORef x
  waiting <- newIORef M.empty
  return $! Prim'TVar n value waiting

newTVar :: a -> STM (TVar a)
newTVar x = Prim'STM (\_ -> newTVarIO x)

readTVarIO :: TVar a -> IO a
readTVarIO (Prim'TVar _ value _) = readIORef value

readTVar :: TVar a -> STM a
readTVar v@(Prim'TVar n value _) = Prim'STM $ \tx -> do
  writes <- readIORef (txWrites tx)
  case M.lookup n writes of
    Just (WriteEntry _ x) -> return (prim'unsafeCoerce x)
    Nothing -> do
      reads' <- readIORef (txReads tx)
      case M.lookup n reads' of
        Just (ReadEntry _ x) -> return (prim'unsafeCoerce x)
        Nothing -> do
          same <- isCurrent tx
          if not same then throwIO Restart else do
            x <- readIORef value
            set (txReads tx) (M.insert n (ReadEntry v x) reads')
            return x

writeTVar :: TVar a -> a -> STM ()
writeTVar v@(Prim'TVar n _ _) x = Prim'STM $ \tx -> do
  writes <- readIORef (txWrites tx)
  set (txWrites tx) (M.insert n (WriteEntry v x) writes)

-- Whether all that the transaction read is still the value of its variable. Then it is so at
-- the clock of now.
isCurrent :: Tx -> IO Bool
isCurrent tx = do
  !now <- readIORef clock
  !seen <- readIORef (txClock tx)
  if now == seen then return True else do
    entries <- readIORef (txReads tx)
    same <- allSame (M.elems entries)
    if same then set (txClock tx) now else return ()
    return same

allSame :: [ReadEntry] -> IO Bool
allSame entries = case entries of
  [] -> return True
  ReadEntry (Prim'TVar _ value _) x : rest -> do
    y <- readIORef value
    if prim'sameObject x y then allSame rest else return False

-- Transactions ---------------------------------------------------------------------------

atomically :: STM a -> IO a
atomically (Prim'STM body) = do
  !me <- prim'threadSelf
  inside <- readIORef running
  case M.lookup me inside of
    Just _ -> throwIO (ErrorCall "Control.Concurrent.STM.atomically was nested")
    Nothing -> transact me body

transact :: Int -> (Tx -> IO a) -> IO a
transact me body = do
  !now <- readIORef clock
  reads' <- newIORef M.empty
  writes <- newIORef M.empty
  seen <- newIORef now
  let !tx = Tx reads' writes seen
  readIORef running >>= \r -> set running (M.insert me () r)
  result <- try (body tx)
  readIORef running >>= \r -> set running (M.delete me r)
  case result of
    Right x -> do
      done <- commit tx
      if done then return x else transact me body
    Left e -> case fromException e of
      Just Retry -> wait me tx >> transact me body
      Just Restart -> transact me body
      Nothing -> throwIO (e :: SomeException)

-- Writes to the variables, unless one that the transaction read has another value.
commit :: Tx -> IO Bool
commit tx = do
  writes <- readIORef (txWrites tx)
  if M.null writes then return True else do
    same <- isCurrent tx
    if not same then return False else do
      waiting <- writeAll M.empty (M.elems writes)
      _ <- next clock
      mapM_ wake (M.elems waiting)
      return True

-- Returns the threads that wait for the variables, in the order in which they began to wait.
writeAll :: IntMap Waiter -> [WriteEntry] -> IO (IntMap Waiter)
writeAll !found entries = case entries of
  [] -> return found
  WriteEntry (Prim'TVar _ value waiting) x : rest -> do
    writeIORef value x
    more <- readIORef waiting
    writeAll (M.union found more) rest

-- A thread that waits for more than one variable is woken once, or the second time would end
-- the next thing that it waits for.
wake :: Waiter -> IO ()
wake (Waiter thread woken) = do
  before <- readIORef woken
  if before then return () else do
    writeIORef woken True
    _ <- prim'threadUnpark thread
    return ()

-- Waits until a variable that the transaction read may have another value.
wait :: Int -> Tx -> IO ()
wait me tx = do
  same <- isCurrent tx
  if not same then return () else do
    entries <- fmap M.elems (readIORef (txReads tx))
    woken <- newIORef False
    !ticket <- next nextTicket
    let !w = Waiter me woken
        change f = mapM_ (\(ReadEntry (Prim'TVar _ _ waiting) _) -> readIORef waiting >>= set waiting . f) entries
        park rc = readIORef woken >>= \ready -> if ready then change (M.delete ticket) else
          if rc < 0 then change (M.delete ticket) >> throwIO BlockedIndefinitelyOnSTM else prim'threadPark >>= park
    change (M.insert ticket w)
    park 0

retry :: STM a
retry = Prim'STM (\_ -> throwIO Retry)

-- What the first one read stays, because a change of it can end the wait of both.
orElse :: STM a -> STM a -> STM a
orElse (Prim'STM a) (Prim'STM b) = Prim'STM $ \tx -> do
  writes <- readIORef (txWrites tx)
  result <- try (a tx)
  case result of
    Right x -> return x
    Left Retry -> writeIORef (txWrites tx) writes >> b tx
    Left Restart -> throwIO Restart

throwSTM :: Exception e => e -> STM a
throwSTM e = Prim'STM (\_ -> throwIO e)

catchSTM :: Exception e => STM a -> (e -> STM a) -> STM a
catchSTM (Prim'STM a) handler = Prim'STM $ \tx -> do
  writes <- readIORef (txWrites tx)
  result <- try (a tx)
  case result of
    Right x -> return x
    Left e -> case handled e of
      Nothing -> throwIO e
      Just x -> do
        writeIORef (txWrites tx) writes
        case handler x of Prim'STM b -> b tx

-- The exception for a handler, which gets none of `Control`.
handled :: Exception e => SomeException -> Maybe e
handled e = case fromException e of
  Just Retry -> Nothing
  Just Restart -> Nothing
  Nothing -> fromException e

unsafeIOToSTM :: IO a -> STM a
unsafeIOToSTM io = Prim'STM (\_ -> io)

registerDelay :: Int -> IO (TVar Bool)
registerDelay us = do
  v <- newTVarIO False
  _ <- forkIO (threadDelay us >> atomically (writeTVar v True))
  return v

instance Functor STM where
  fmap f (Prim'STM a) = Prim'STM (\tx -> fmap f (a tx))

instance Applicative STM where
  pure x = Prim'STM (\_ -> return x)
  Prim'STM f <*> Prim'STM a = Prim'STM (\tx -> f tx >>= \g -> fmap g (a tx))
  Prim'STM a *> Prim'STM b = Prim'STM (\tx -> a tx >> b tx)

instance Monad STM where
  Prim'STM a >>= k = Prim'STM (\tx -> a tx >>= \x -> case k x of Prim'STM b -> b tx)

instance Alternative STM where
  empty = retry
  (<|>) = orElse

instance MonadPlus STM

instance MonadFix STM where
  mfix k = Prim'STM (\tx -> mfix (\x -> case k x of Prim'STM a -> a tx))

instance Semigroup a => Semigroup (STM a) where
  a <> b = (<>) <$> a <*> b

instance Monoid a => Monoid (STM a) where
  mempty = pure mempty
