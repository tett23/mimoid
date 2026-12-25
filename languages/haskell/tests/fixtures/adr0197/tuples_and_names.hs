module Main where
import Data.Char (isAsciiLower, isAsciiUpper)
import Data.List
import Data.Ord
import Data.Semigroup

type T15 = (Int, Bool, Int, Bool, Int, Bool, Int, Bool, Int, Bool, Int, Bool, Int, Bool, Int)

t15 :: T15
t15 = (1, True, 3, False, 5, True, 7, False, 9, True, 11, False, 13, True, 15)

main :: IO ()
main = do
  print t15
  print (1, 'a', "b", Just (-2), [()])
  print (1, 2, 3, 4)
  print [(1, 2, 3, 4, 5, 6), (6, 5, 4, 3, 2, 1)]
  print (showsPrec 11 (1, 2, 3, 4, 5, 6, 7) "!")
  print (t15 == t15, compare t15 (minBound :: T15), t15 < maxBound)
  print (minBound :: (Bool, Bool), maxBound :: (Bool, Int, Bool), maxBound :: (Ordering, Bool, (), Bool))
  print (read "(1,True)" :: (Int, Bool))
  print (read " ( 1 , ( True ,'x' ) , [ 2 , 3 ] ) " :: (Int, (Bool, Char), [Int]))
  print (read "((((1,2))))" :: (Int, Int))
  print (read (show t15) == t15)
  print (reads "(1,2) rest" :: [((Int, Int), String)])
  print (reads "(1,2" :: [((Int, Int), String)])
  print (reads "(1,2,3)" :: [((Int, Int), String)])
  print (read "[(1,2,3,4),(5,6,7,8)]" :: [(Int, Int, Int, Int)])
  print (Down 1.0, Just (Down (-2)), [Down 'x'])
  print (showsPrec 10 (Down 1) "", showsPrec 11 (Down 1) "")
  print (read "Down 1" :: Down Int)
  print (read " ( Down ( 1 ) ) " :: Down Int)
  print (read "Down (Down True)" :: Down (Down Bool))
  print (reads "Down1" :: [(Down Int, String)])
  print (reads "Down Down True" :: [(Down (Down Bool), String)])
  print (read "(Down 1,Down True)" :: (Down Int, Down Bool))
  print (getDown (Down 5), sortOn Down [1, 3, 2])
  print (("a", [1]) <> ("b", [2]), ("a", LT, "c") <> ("d", GT, "f"))
  print (("a", "b", "c", "d") <> mempty, ("a", "b", "c", "d", "e") <> ("a", "b", "c", "d", "e"))
  print (stimes 2 ("a", [1]), mconcat [(Sum 1, Any True), (Sum 3, Any False)])
  print (stripPrefix "foo" "foobar", stripPrefix "foo" "fo", stripPrefix "" "a", stripPrefix "a" "ba")
  print ("bar" `isSuffixOf` "foobar", "" `isSuffixOf` "", "foobar" `isSuffixOf` "bar", "ba" `isSuffixOf` "bar")
  print ("fo" `isPrefixOf` "foo", "oo" `isPrefixOf` "foo", "ob" `isInfixOf` "foobar", "x" `isInfixOf` "foo")
  print (take 3 (maybe [] id (stripPrefix [1, 2] [1 ..])), [1, 2] `isPrefixOf` [1 ..], [5, 6] `isInfixOf` [1 ..])
  print (uncons "abc", uncons "", fmap fst (uncons (1 : undefined)))
  print (dropWhileEnd (== ' ') "a b  ", dropWhileEnd (> 3) [1, 5, 2, 4, 5], take 2 (dropWhileEnd (> 9) [1 ..]))
  print (filter isAsciiLower ['\0' .. '\300'], filter isAsciiUpper ['\0' .. '\300'])
