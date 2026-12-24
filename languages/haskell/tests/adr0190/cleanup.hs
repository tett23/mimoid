module Main where

import Control.Exception
import System.Exit

newtype N = N Int deriving (Show, Eq)
instance Exception N

shown :: Show a => IO a -> IO ()
shown io = do
  r <- try io
  putStrLn (either (\e -> "exception " ++ show (e :: SomeException)) show r)

main :: IO ()
main = do
  shown (bracket (putStrLn "get" >> return 1) (\_ -> putStrLn "put") (\a -> return (a + 1 :: Int)))
  shown (bracket (putStrLn "get") (\_ -> putStrLn "put") (\_ -> throwIO (N 1) :: IO ()))
  shown (bracket (return ()) (\_ -> throwIO (N 2)) (\_ -> throwIO (N 1) :: IO ()) :: IO ())
  shown (bracket (throwIO (N 0)) (\_ -> putStrLn "put") (\_ -> return ()) :: IO ())
  shown (bracket_ (putStrLn "get") (putStrLn "put") (evaluate (div 1 (0 :: Int))))
  shown (bracketOnError (return 'a') (\_ -> putStrLn "put") return)
  shown (bracketOnError (return 'a') (\_ -> putStrLn "put") (\_ -> throwIO (N 3) :: IO Char))
  shown (throwIO (N 1) `finally` throwIO (N 2) :: IO ())
  shown (return 'b' `finally` putStrLn "last")
  shown (throwIO (N 1) `onException` putStrLn "clean" :: IO ())
  shown (mask (\restore -> restore (return 'c') `onException` putStrLn "no"))
  shown (mask $ \restore -> restore (return 'd') >>= \c -> restore (return [c, 'e']))
  shown (mask_ (return 1 :: IO Int) >>= \a -> uninterruptibleMask_ (return (a + 1)))
  shown (uninterruptibleMask (\restore -> restore (throwIO (N 4)) :: IO ()))
  let handlers = [Handler (\e -> return (show (e :: ArithException))), Handler (\(N n) -> return ("N " ++ show n))]
  shown (throwIO (N 5) `catches` handlers)
  shown (evaluate (show (div 1 (0 :: Int))) `catches` handlers)
  shown (evaluate (error "e") `catches` handlers)
  shown (evaluate (div 1 (0 :: Int)) `catches` map (fmap length) handlers)
  let odd' (N n) = if odd n then Just n else Nothing
  shown (catchJust odd' (throwIO (N 7)) (return . negate))
  shown (catchJust odd' (throwIO (N 8)) (return . negate))
  shown (handleJust odd' return (throwIO (N 9)))
  shown (tryJust odd' (throwIO (N 11) :: IO ()))
  shown (tryJust odd' (throwIO (N 12) :: IO ()))
  shown (tryJust odd' (return 'd'))
  shown (exitWith (ExitFailure 0) :: IO ())
  shown (exitWith (ExitFailure 3) :: IO ())
  shown (try exitFailure :: IO (Either ExitCode ()))
