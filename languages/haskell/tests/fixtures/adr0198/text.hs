{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.Text as T
import Data.Text (Text)
import Data.Char (isSpace, isUpper)
import Control.Exception

err :: Show a => a -> IO ()
err x = do
  r <- try (evaluate (length (show x)))
  case r of
    Left (ErrorCall m) -> putStrLn (concat (take 1 (lines m)))
    Right n -> putStrLn ("no error " ++ show n)

main :: IO ()
main = do
  let t = "h\233llo, w\246rld \128512" :: Text
      u = "  a b  c " :: Text
  print (t, T.length t, T.reverse t)
  print ((T.pack "a\xD800z", T.singleton '\xDFFF', T.cons '\xD900' "a"), T.snoc "a" '\xD900')
  print (T.map (const '\xD800') "ab", T.isAscii t, T.isAscii "ab")
  print ((T.uncons t, T.unsnoc t, T.uncons ""), T.unsnoc "")
  print ((T.head t, T.last t, T.tail t), T.init t)
  print ((T.compareLength t 3, T.compareLength t 14, T.compareLength t 99), T.copy t)
  print ((T.measureOff 3 t, T.measureOff 99 t, T.measureOff 0 t), T.measureOff 14 t)
  print (T.intercalate ", " ["a", "", "b"], T.intersperse '-' "abc", T.transpose ["green", "orange"])
  print (T.replace "l" "LL" t, T.replace "ll" "" t, T.replace "oo" "foo" "ofofoooo")
  print ((T.toUpper "stra\223e \64257", T.toLower "\304A\931", T.toCaseFold "Stra\223E\931"), T.toTitle "hello wORLD it's 1st \454 ab-cd")
  print ((T.justifyLeft 5 '.' "ab", T.justifyRight 5 '.' "ab", T.center 8 'x' "HS"), (T.center 7 'x' "HS", T.center 1 'x' "HS"))
  print ((T.foldl (flip (:)) [] t, T.foldl' (flip (:)) [] t, T.foldr (:) [] t), T.foldr' (:) [] t)
  print ((T.foldl1 max t, T.foldl1' min t, T.foldr1 min t), (T.maximum t, T.minimum t))
  print ((T.concat ["a", "b"], T.concatMap (\c -> T.pack [c, c]) t, T.any isSpace t), T.all isSpace t)
  print ((T.scanl max 'a' "bca", T.scanl1 max "bcad", T.scanr max 'a' "bca"), (T.scanr1 max "acb", T.scanl1 max ""))
  print (T.mapAccumL (\a c -> (a + 1, succ c)) (0 :: Int) t, T.mapAccumR (\a c -> (a + 1, if even a then c else 'x')) (0 :: Int) t)
  print ((T.replicate 3 "ab", T.replicate (-1) "ab", T.replicate 3 ""), (T.unfoldr (\c -> if c > 'e' then Nothing else Just (c, succ c)) 'a', T.unfoldrN 2 (\c -> Just (c, succ c)) 'a'))
  print ((T.take 3 t, T.takeEnd 3 t, T.drop 3 t), (T.dropEnd 3 t, T.take (-1) t, T.takeEnd 0 t), T.dropEnd (-1) t)
  print ((T.takeWhile (/= 'w') t, T.takeWhileEnd (/= 'w') t, T.dropWhile (/= 'w') t), (T.dropWhileEnd (/= 'w') t, T.dropAround isSpace u))
  print ((T.strip u, T.stripStart u, T.stripEnd u), (T.splitAt 4 t, T.splitAt 99 t))
  print ((T.breakOn ", " t, T.breakOn "zz" t, T.breakOnEnd "l" t), (T.breakOnEnd "zz" t, T.breakOnAll "l" t, T.breakOnAll "/" "a/b/c/"))
  print ((T.break (== ',') t, T.span (/= ',') t, T.group "aabccc"), T.groupBy (\a b -> isUpper a == isUpper b) "aaBBcD")
  print ((T.inits "a\233b", T.tails "a\233b", T.splitOn "\r\n" "a\r\nb\r\nd\r\ne"), (T.splitOn "aaa" "aaaXaaaXaaaXaaa", T.splitOn "x" "x", T.splitOn "x" ""))
  print ((T.split (== 'a') "aabbaca", T.split (== 'a') "", T.chunksOf 3 "foobarbaz1"), (T.chunksOf 0 "ab", T.chunksOf 4 ""))
  print ((T.lines "a\nb\n\nc", T.lines "a\n", T.words u), (T.unlines ["a", "b"], T.unwords ["a", "", "b"]))
  print ((T.isPrefixOf "h" t, T.isSuffixOf "\128512" t, T.isInfixOf "w" t), T.isInfixOf "" t)
  print ((T.stripPrefix "h" t, T.stripPrefix "x" t, T.stripSuffix "\128512" t), T.stripSuffix "x" t)
  print ((T.commonPrefixes "foobar" "fooquux", T.commonPrefixes "veeble" "fetzer", T.commonPrefixes "\233a" "\232a"), T.commonPrefixes "" "a")
  print ((T.filter (/= 'l') t, T.find (> 'n') t, T.find (> '\1000000') t), (T.elem 'w' t, T.partition (> 'l') t))
  print ((T.index t 1, T.findIndex (== 'w') t, T.findIndex (== 'z') t), (T.count "l" t, T.count "aa" "aaaaa"))
  print ((T.zip t "abc", T.zipWith max t "xyz\1000", T.show (1.5 :: Double)), T.show 'a')
  print ((compare t "z", t == t, t <> u), (mconcat [t, u, "x"], mempty :: Text))
  print (compare ("\65535" :: Text) "\65536", compare ("a" :: Text) "ab", T.unpack t)
  r <- T.foldlM' (\n c -> print c >> return (n + 1)) (0 :: Int) "ab"
  p <- T.spanM (\c -> print c >> return (c < 'c')) "abcd"
  q <- T.spanEndM (\c -> print c >> return (c > 'c')) "abcde"
  print (r, p, q)
  err (T.head ""); err (T.last ""); err (T.tail ""); err (T.init "")
  err (T.foldl1 max ""); err (T.foldl1' max ""); err (T.foldr1 max ""); err (T.maximum ""); err (T.minimum "")
  err (T.index "ab" 2); err (T.index "ab" (-1)); err (T.splitOn "" "a"); err (T.breakOn "" "a")
  err (T.breakOnEnd "" "a"); err (T.breakOnAll "" "a"); err (T.count "" "a"); err (T.replace "" "a" "b")
