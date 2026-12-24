{-# LANGUAGE ExistentialQuantification #-}
module Main where

import Control.Exception
import Data.Typeable
import qualified M
import qualified N

data E = E Int deriving (Show)
newtype F = F Int deriving (Show)
data P a = P a deriving (Show)
type T = E

instance Exception E
instance Exception F
instance (Typeable a, Show a) => Exception (P a)

-- A hierarchy: `A` and `B` are below `Top`.
data Top = forall e. Exception e => Top e
instance Show Top where
  showsPrec d (Top e) = showsPrec d e
instance Exception Top

data A = A deriving (Show)
data B = B deriving (Show)
instance Exception A where
  toException = toException . Top
  fromException x = fromException x >>= \(Top e) -> cast e
instance Exception B where
  toException = toException . Top
  fromException x = fromException x >>= \(Top e) -> cast e

catchE :: IO () -> IO ()
catchE io = do
  r <- try io
  case r of
    Left (E n) -> putStrLn ("E " ++ show n)
    Right () -> putStrLn "no exception"

main :: IO ()
main = do
  r1 <- try (try (throwIO (E 3))) :: IO (Either E (Either F ()))
  print r1
  r2 <- try (try (throwIO (F 3))) :: IO (Either F (Either E ()))
  print r2
  r3 <- try (evaluate (throw (E 3))) :: IO (Either E ())
  print r3
  r4 <- try (try (throwIO (P (1 :: Int)))) :: IO (Either (P Int) (Either (P Bool) ()))
  print r4
  r5 <- try (try (throwIO (M.E 1))) :: IO (Either M.E (Either N.E ()))
  print r5
  r6 <- try (throwIO (E 6)) :: IO (Either T ())
  print r6
  print (fmap show (fromException (toException (E 1)) :: Maybe ErrorCall))
  r7 <- try (throwIO A) :: IO (Either Top ())
  print r7
  r8 <- try (try (throwIO A)) :: IO (Either A (Either B ()))
  print r8
  a1 <- try (throwIO UserInterrupt) :: IO (Either SomeAsyncException ())
  print a1
  a2 <- try (try (throwIO UserInterrupt)) :: IO (Either AsyncException (Either IOException ()))
  print a2
  n <- try (throwIO (toException (toException (F 2)))) :: IO (Either F ())
  print n
  catchE (throwIO (E 9) `catch` \e -> putStrLn ("F " ++ show (e :: F)))
  catchE (handle (\e -> putStrLn (show (e :: ArithException))) (throwIO (E 10)))
  print (toException (ErrorCall "s"), Just (toException (E 1)))
  putStrLn (displayException (toException (ErrorCall "t")))
  print (cast 'a' :: Maybe Int, cast 'a' :: Maybe Char, gcast (Just 'a') :: Maybe (Maybe Char))
  print (typeRep (Proxy :: Proxy (Maybe [Int])), typeOf (Just "s"), typeRep (Proxy :: Proxy []))
  print (typeRep (Proxy :: Proxy (Int -> (Int -> Bool) -> Maybe (Int -> Int))))
  print (typeRep (Proxy :: Proxy (Int, String, ())), typeRep (Proxy :: Proxy (,)), typeRep (Proxy :: Proxy ((,) Int)))
  print (typeRep (Proxy :: Proxy (Either (Maybe Int) [P T])), typeOf main, showsPrec 11 (typeOf (Just 'a')) "")
  print (typeOf (M.E 1) == typeOf (N.E 1), typeOf (E 1) == typeRep (Proxy :: Proxy T), typeOf (P 'a') == typeOf (P True))
