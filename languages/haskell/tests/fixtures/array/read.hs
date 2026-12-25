import Data.Array
import Data.Array.Unboxed (UArray)
import qualified Data.Array.Unboxed as U
import Text.Read (readMaybe)

main :: IO ()
main = do
  let a = listArray ((0, 'a'), (1, 'b')) [Just 1, Nothing, Just (-2), Just 3] :: Array (Int, Char) (Maybe Int)
  print (read (show a) == a, readsPrec 11 (show a) == [(a, "")], readsPrec 10 (show a) == [(a, "")])
  print (read (" ( " ++ show [a, a] ++ " ) ") == [a, a])
  let u = U.listArray (-1, 1) [0.5, -2, 1 / 0] :: UArray Int Double
  print u
  print (readsPrec 9 (show u) == [(u, "")], readsPrec 10 (show u) == [(u, "")], readsPrec 11 (show u) == [(u, "")], readsPrec 11 ("(" ++ show u ++ ")") == [(u, "")])
  print (readMaybe "array (0,1) [(0,1),(1,2)]" :: Maybe (UArray Int Int))
  print (readMaybe "array (0,1) [(0,'x'),(1,2)]" :: Maybe (Array Int Char))
  print (read "array (0,2) [(2,'c'),(0,'a')]" ! 2 :: Char)
