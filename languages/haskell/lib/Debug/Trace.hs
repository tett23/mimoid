-- Debug.Trace (ADR 0291).
module Debug.Trace
  ( trace
  , traceId
  , traceShow
  , traceShowId
  , traceWith
  , traceShowWith
  , traceStack
  , traceIO
  , traceM
  , traceShowM
  , putTraceMsg
  , traceEvent
  , traceEventWith
  , traceEventIO
  , flushEventLog
  , traceMarker
  , traceMarkerIO
  ) where

import System.IO.Unsafe (unsafePerformIO)

data Prim'Str

prim'strPack :: String -> Prim'Str
prim'packedLen :: Prim'Str -> Int
prim'hPutBytes :: Int -> Prim'Str -> Int -> IO Int

-- | Writes the line with one write, after the whole string is known. A failed write is
-- ignored: tracing does not change the result of the program.
traceIO :: String -> IO ()
traceIO s = do
  line (filter isWritten s)
  if hasNull s
    then line "WARNING: previous trace message had null bytes"
    else return ()
  where
    line t = write (prim'strPack (t ++ "\n"))
    write b = prim'hPutBytes 2 b (prim'packedLen b) >> return ()
    -- A loop, unlike 'elem': a long string does not use the stack.
    hasNull [] = False
    hasNull (c:cs) = if c == '\0' then True else hasNull cs
    isWritten c = c /= '\0' && (c < '\xD800' || c > '\xDFFF')

putTraceMsg :: String -> IO ()
putTraceMsg = traceIO

trace :: String -> a -> a
trace s e = unsafePerformIO (traceIO s >> return e)

traceId :: String -> String
traceId a = trace a a

traceShow :: Show a => a -> b -> b
traceShow a = trace (show a)

traceShowId :: Show a => a -> a
traceShowId a = trace (show a) a

traceWith :: (a -> String) -> a -> a
traceWith f a = trace (f a) a

traceShowWith :: Show b => (a -> b) -> a -> a
traceShowWith f a = trace (show (f a)) a

-- | There is no call stack to write.
traceStack :: String -> a -> a
traceStack = trace

traceM :: Applicative f => String -> f ()
traceM s = trace s (pure ())

traceShowM :: (Show a, Applicative f) => a -> f ()
traceShowM a = traceM (show a)

-- There is no event log. The string is evaluated, as GHC does.

traceEvent :: String -> a -> a
traceEvent [] e = e
traceEvent (c:cs) e = c `seq` traceEvent cs e

traceEventWith :: (a -> String) -> a -> a
traceEventWith f a = traceEvent (f a) a

traceEventIO :: String -> IO ()
traceEventIO s = do
  u <- return ()
  traceEvent s (return u)

traceMarker :: String -> a -> a
traceMarker = traceEvent

traceMarkerIO :: String -> IO ()
traceMarkerIO = traceEventIO

flushEventLog :: IO ()
flushEventLog = return ()
