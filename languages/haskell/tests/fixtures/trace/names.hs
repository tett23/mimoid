module Main where
import Debug.Trace
  ( flushEventLog, putTraceMsg, trace, traceEvent, traceEventIO, traceEventWith, traceIO
  , traceId, traceM, traceMarker, traceMarkerIO, traceShow, traceShowId, traceShowM
  , traceShowWith, traceStack, traceWith )

a1, a2, a3, a4 :: String -> a -> a
a1 = trace
a2 = traceStack
a3 = traceEvent
a4 = traceMarker

b1, b2, b3, b4 :: String -> IO ()
b1 = traceIO
b2 = putTraceMsg
b3 = traceEventIO
b4 = traceMarkerIO

c :: String -> String
c = traceId

d :: Show a => a -> b -> b
d = traceShow

e :: Show a => a -> a
e = traceShowId

f1, f2 :: (a -> String) -> a -> a
f1 = traceWith
f2 = traceEventWith

g :: Show b => (a -> b) -> a -> a
g = traceShowWith

h :: Applicative f => String -> f ()
h = traceM

i :: (Show a, Applicative f) => a -> f ()
i = traceShowM

j :: IO ()
j = flushEventLog

main :: IO ()
main = j
