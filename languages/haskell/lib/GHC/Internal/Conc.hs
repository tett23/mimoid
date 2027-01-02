{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE UnboxedTuples #-}
-- Threads and `MVar` (ADR 0216). One thread runs at a time, and another one gets the turn when a
-- host effect waits, when a value is needed that another thread evaluates, or at a safepoint
-- (ADR 0250). Every action can have a safepoint, so a function that reads an `IORef` and writes it
-- back does both in `prim'holdTurn`. There it evaluates no value of the program, not even the
-- reference that it got, and waits for nothing.
module GHC.Internal.Conc
  ( ThreadId
  , forkIO
  , forkIOWithUnmask
  , forkFinally
  , myThreadId
  , throwTo
  , killThread
  , yield
  , threadDelay
  , prim'holdTurn
  , without
  , MVar
  , newMVar
  , newEmptyMVar
  , takeMVar
  , putMVar
  , readMVar
  , tryTakeMVar
  , tryPutMVar
  , tryReadMVar
  , isEmptyMVar
  , BlockedIndefinitelyOnMVar (..)
  ) where

import Data.IORef
import GHC.Internal.Exception
import GHC.Internal.IOError (ioErrFromCode)

-- Starts a thread that runs the action, and returns its number or a failure.
prim'threadFork :: IO () -> IO Int
prim'threadSelf :: IO Int
-- Waits until another thread unparks this one. The result is negative when no thread can.
prim'threadPark :: IO Int
prim'threadUnpark :: Int -> IO Int
prim'threadYield :: IO Int
prim'threadDelay :: Int -> IO Int
prim'threadThrowTo :: Int -> SomeException -> IO Int
prim'sameIORef :: IORef a -> IORef a -> Bool
prim'strPack :: String -> Prim'Str
prim'strAppend :: Prim'Str -> Prim'Str -> Prim'Str
prim'typeName :: TypeRep -> Prim'Str
prim'packedLen :: Prim'Str -> Int
prim'packedByte :: Prim'Str -> Int -> Int
prim'hPutBytes :: Int -> Prim'Str -> Int -> IO Int

-- Threads --------------------------------------------------------------------------------

newtype ThreadId = Prim'ThreadId Int

instance Eq ThreadId where
  Prim'ThreadId a == Prim'ThreadId b = a == b

instance Ord ThreadId where
  compare (Prim'ThreadId a) (Prim'ThreadId b) = compare a b

instance Show ThreadId where
  showsPrec d (Prim'ThreadId n) = showString "ThreadId " . showsPrec d n

data BlockedIndefinitelyOnMVar = BlockedIndefinitelyOnMVar

instance Show BlockedIndefinitelyOnMVar where
  showsPrec _ _ = showString "thread blocked indefinitely in an MVar operation"

instance Exception BlockedIndefinitelyOnMVar

forkIO :: IO () -> IO ThreadId
forkIO action = do
  parentMask <- prim'threadGetMask
  n <- prim'threadFork (prim'threadSetMask parentMask >> runThread action)
  if n < 0 then ioError (ioErrFromCode "forkIO" Nothing n) else return (Prim'ThreadId n)

forkIOWithUnmask :: ((forall a. IO a -> IO a) -> IO ()) -> IO ThreadId
forkIOWithUnmask io = do
  parentMask <- prim'threadGetMask
  n <- prim'threadFork (prim'threadSetMask parentMask >> runThread (io unmask))
  if n < 0 then ioError (ioErrFromCode "forkIOWithUnmask" Nothing n) else return (Prim'ThreadId n)
  where
    unmask :: forall a. IO a -> IO a
    unmask = prim'restoreMask 0

throwTo :: Exception e => ThreadId -> e -> IO ()
throwTo (Prim'ThreadId n) e = do
  me <- prim'threadSelf
  let se = toException e
  if n == me
    then prim'throwIO se
    else do
      rc <- prim'threadThrowTo n se
      if rc == (0 - 4) then prim'threadRaisePending 1 >> return () else return ()

killThread :: ThreadId -> IO ()
killThread tid = throwTo tid ThreadKilled

-- An exception ends only its thread, with a message unless it is one of the two that tell a
-- thread to end.
runThread :: IO () -> IO ()
runThread action = action `catch` \e -> case fromException e of
  Just BlockedIndefinitelyOnMVar -> return ()
  Nothing -> case fromException e of
    Just BlockedIndefinitelyOnSTM -> return ()
    Nothing -> case fromException e of
      Just ThreadKilled -> return ()
      _ -> report e

-- The message of `uncaughtException` in `GHC.Internal.Exception`, but for an exit code too. It is
-- written again here, so that a program without threads stays as it is.
report :: SomeException -> IO ()
report (SomeException e) = do
  message <- evaluate (prim'strPack (take 65536 (displayException e))) `catch` hidden
  let line = foldr prim'strAppend (end message)
        [prim'strPack "mimoid: uncaught exception ", prim'typeName (typeOf e), prim'strPack ": ", message]
  _ <- prim'hPutBytes 2 line (prim'packedLen line)
  return ()
  where
    hidden :: SomeException -> IO Prim'Str
    hidden _ = return (prim'strPack "(exception while showing the message)")
    end m = case prim'packedLen m of
      n | n > 0 && prim'packedByte m (n - 1) == 10 -> prim'strPack ""
      _ -> prim'strPack "\n"

forkFinally :: IO a -> (Either SomeException a -> IO ()) -> IO ThreadId
forkFinally action end = prim'maskWith 1 (\prev -> forkIO (try (prim'restoreMask prev action) >>= end))

myThreadId :: IO ThreadId
myThreadId = fmap Prim'ThreadId prim'threadSelf

yield :: IO ()
yield = prim'threadYield >> return ()

threadDelay :: Int -> IO ()
threadDelay us = do
  rc <- prim'threadDelay us
  if rc == (0 - 4)
    then prim'threadRaisePending 1 >> return ()
    else if rc < 0 then ioError (ioErrFromCode "threadDelay" Nothing rc) else return ()

-- MVar -----------------------------------------------------------------------------------

newtype MVar a = Prim'MVar (IORef (State a))

instance Eq (MVar a) where
  Prim'MVar a == Prim'MVar b = prim'sameIORef a b

data State a
  -- The value, and the threads that wait to put another one.
  = Full a !(Queue (Putter a))
  -- The threads that wait to read, the newest first, and those that wait to take.
  | Empty ![Taker a] !(Queue (Taker a))

-- The number of the thread, its value, and whether the value is in the `MVar`.
data Putter a = Putter !Int a !(IORef Bool)

-- The number of the thread, and the value that it gets.
data Taker a = Taker !Int !(IORef (Maybe a))

-- The front, and the back in reverse.
data Queue a = Queue ![a] ![a]

noQueue :: Queue a
noQueue = Queue [] []

push :: Queue a -> a -> Queue a
push (Queue front back) !x = Queue front (x : back)

pop :: Queue a -> Maybe (a, Queue a)
pop (Queue front back) = case front of
  x : rest -> Just (x, Queue rest back)
  [] -> case reverse back of
    x : rest -> Just (x, Queue rest [])
    [] -> Nothing

-- A list without the elements that `p` holds for. It is evaluated to its end.
without :: (a -> Bool) -> [a] -> [a]
without p list = case list of
  x : rest -> case without p rest of
    !others -> if p x then others else x : others
  [] -> []

withoutQueue :: (a -> Bool) -> Queue a -> Queue a
withoutQueue p (Queue front back) = Queue (without p front) (without p back)

-- Writes a state that is evaluated first.
set :: IORef (State a) -> State a -> IO ()
set r !s = writeIORef r s

wake :: Int -> IO ()
wake n = prim'threadUnpark n >> return ()

give :: a -> Taker a -> IO ()
give x (Taker n slot) = writeIORef slot (Just x) >> wake n

newMVar :: a -> IO (MVar a)
newMVar x = new (Full x noQueue)

newEmptyMVar :: IO (MVar a)
newEmptyMVar = new (Empty [] noQueue)

new :: State a -> IO (MVar a)
new !s = fmap Prim'MVar (newIORef s)

-- A function that can wait first tries without that, which is the usual case and costs less. Then it
-- looks again while it holds the turn, because another thread can have come in between.

-- Runs `io` while it holds the turn, and then the action that `io` returns. That action is where a
-- function waits, because nothing in `io` may.
held :: IO (IO a) -> IO a
held !io = prim'holdTurn io >>= \next -> next

-- The action that parks the thread until `ready` gives a result. When no thread can give one, or an
-- exception ends the wait, `leave` takes the thread out of the `MVar`. The thread that holds the
-- turn calls this right after it has put itself into the `MVar`: from then on an exception of
-- another thread comes only in the wait, where `leave` runs, and not at a safepoint.
await :: IO (Maybe b) -> IO () -> IO (IO b)
await ready leave = do
  mask <- prim'threadGetMask
  _ <- prim'threadSetMask (if mask < 1 then 1 else mask)
  return (waitWith mask ready leave)

waitWith :: Int -> IO (Maybe b) -> IO () -> IO b
waitWith mask ready leave = go 0
  where
    go rc = ready >>= \result -> case result of
      Just x -> unmasked (return x)
      Nothing
        | rc < 0 -> prim'holdTurn (ended rc) >>= \interrupted ->
            if interrupted then go 0 else unmasked (throwIO BlockedIndefinitelyOnMVar)
        | otherwise -> prim'threadPark >>= go
    unmasked next = prim'threadSetMask mask >> next
    -- Another thread can have given the result since the wait ended, so it is looked at again. Or
    -- it took its exception back: then this one waits on, at its place in the queue.
    ended rc = ready >>= \result -> case result of
      Just _ -> return True
      Nothing
        | rc == (0 - 4) -> prim'catch (prim'threadRaisePending 1)
            (\e -> leave >> unmasked (prim'throwIO e)) >> return True
        | otherwise -> leave >> return False

-- An exception does not set the state of the mask back before `catch` does.
waitWith'masked :: Int -> IO (Maybe b) -> IO () -> IO b
waitWith'masked mask ready leave = do
  r <- waitWith (if mask < 1 then 1 else mask) ready leave
  _ <- prim'threadSetMask mask
  return r

takeMVar :: MVar a -> IO a
takeMVar m@(Prim'MVar r) = tryTakeMVar m >>= \taken -> case taken of
  Just x -> return x
  Nothing -> held (readIORef r >>= \s -> case s of
    Full x putters -> takeFull r putters >> return (return x)
    Empty readers takers -> do
      t <- newTaker
      set r (Empty readers (push takers t))
      awaitValue r t)

readMVar :: MVar a -> IO a
readMVar m@(Prim'MVar r) = tryReadMVar m >>= \found -> case found of
  Just x -> return x
  Nothing -> held (readIORef r >>= \s -> case s of
    Full x _ -> return (return x)
    Empty readers takers -> do
      t <- newTaker
      set r (Empty (t : readers) takers)
      awaitValue r t)

newTaker :: IO (Taker a)
newTaker = do
  me <- prim'threadSelf
  slot <- newIORef Nothing
  return $! Taker me slot

awaitValue :: IORef (State a) -> Taker a -> IO (IO a)
awaitValue r (Taker me slot) = await (readIORef slot) (readIORef r >>= \s -> case s of
  Empty readers takers -> set r (Empty (without mine readers) (withoutQueue mine takers))
  Full _ _ -> return ())
  where
    mine (Taker n _) = n == me

putMVar :: MVar a -> a -> IO ()
putMVar m@(Prim'MVar r) x = tryPutMVar m x >>= \done -> if done then return () else
  held (readIORef r >>= \s -> case s of
    Empty readers takers -> putEmpty r x readers takers >> return (return ())
    Full y putters -> do
      me <- prim'threadSelf
      slot <- newIORef False
      set r (Full y (push putters (Putter me x slot)))
      await (fmap (\ok -> if ok then Just () else Nothing) (readIORef slot)) (leave me))
  where
    leave me = readIORef r >>= \s -> case s of
      Full y putters -> set r (Full y (withoutQueue (\(Putter n _ _) -> n == me) putters))
      Empty _ _ -> return ()

tryTakeMVar :: MVar a -> IO (Maybe a)
tryTakeMVar (Prim'MVar !r) = prim'holdTurn (IO (\w -> case readIORef r of
  IO get -> case get w of
    (# w1, s #) -> case s of
      Empty _ _ -> (# w1, Nothing #)
      Full x putters -> case takeFull r putters of
        IO act -> case act w1 of (# w2, _ #) -> (# w2, Just x #)))

tryPutMVar :: MVar a -> a -> IO Bool
tryPutMVar (Prim'MVar !r) x = prim'holdTurn (IO (\w -> case readIORef r of
  IO get -> case get w of
    (# w1, s #) -> case s of
      Full _ _ -> (# w1, False #)
      Empty readers takers -> case putEmpty r x readers takers of
        IO act -> case act w1 of (# w2, _ #) -> (# w2, True #)))

-- The value leaves the `MVar`, and that of the first thread that waits to put one comes in.
takeFull :: IORef (State a) -> Queue (Putter a) -> IO ()
takeFull r putters = case pop putters of
  Nothing -> set r (Empty [] noQueue)
  Just (Putter n y slot, rest) -> do
    set r (Full y rest)
    writeIORef slot True
    wake n

-- The value goes to all threads that wait to read, and then to the first one that waits to take.
putEmpty :: IORef (State a) -> a -> [Taker a] -> Queue (Taker a) -> IO ()
putEmpty r x readers takers = case pop takers of
  Nothing -> set r (Full x noQueue) >> mapM_ (give x) (reverse readers)
  Just (t, rest) -> do
    set r (Empty [] rest)
    mapM_ (give x) (reverse readers)
    give x t

tryReadMVar :: MVar a -> IO (Maybe a)
tryReadMVar (Prim'MVar r) = readIORef r >>= \s -> case s of
  Full x _ -> return (Just x)
  Empty _ _ -> return Nothing

isEmptyMVar :: MVar a -> IO Bool
isEmptyMVar (Prim'MVar r) = readIORef r >>= \s -> case s of
  Full _ _ -> return False
  Empty _ _ -> return True
