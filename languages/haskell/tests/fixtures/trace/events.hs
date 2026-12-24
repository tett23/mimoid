module Main where
import Control.Exception
import Debug.Trace

failure :: Int -> IO ()
failure n = do
  r <- try (evaluate n)
  putStrLn (either (\(ErrorCall m) -> m) show r)

main :: IO ()
main = do
  print (traceEvent "ev" (1 :: Int))
  print (traceMarker "mk" (2 :: Int))
  print (traceEventWith show (3 :: Int))
  traceEventIO "ev"
  traceMarkerIO "mk"
  flushEventLog
  failure (traceEvent (error "boom") 1)
  failure (traceEvent (replicate 20000 'a' ++ error "end") 1)
  failure (traceMarker (error "marker") 1)
  failure (traceEventWith (\_ -> error "with") 1)
  r <- try (traceEventIO (error "io"))
  putStrLn (either (\(ErrorCall m) -> m) (const "no exception") r)
  seq (traceEventIO (error "not run")) (putStrLn "end")
