module Main where
import qualified Data.Map as M
import qualified Data.IntMap as IM
import qualified Data.Set as S
import qualified Data.Text as T
import Data.List
import qualified Control.Monad as C
import Data.Char
import Data.Maybe
import Data.Foldable (for_, traverse_, asum, toList)
import qualified Data.Foldable as F
import Control.Monad
import Data.IORef
import Control.Exception (evaluate, try, throwIO)
n :: Int
n = 100000
xs :: [Int]
xs = [1 .. n]
cs :: String
cs = replicate n 'a'
main :: IO ()
main = print (fmap length (mapM (\x -> if x > n then Nothing else Just x) xs))
