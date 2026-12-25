{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.ByteString as B
import qualified Data.ByteString.Lazy as L
import qualified Data.ByteString.Lazy.Char8 as LC
import qualified Data.ByteString.Short as Sh
import Control.Exception

err :: Show a => a -> IO ()
err x = do
  r <- try (evaluate (length (show x)))
  case r of
    Left (ErrorCall m) -> putStrLn (concat (take 1 (lines m)))
    Right n -> putStrLn ("no error " ++ show n)

ch :: L.ByteString -> [Int]
ch = map B.length . L.toChunks

main :: IO ()
main = do
  let t = L.fromChunks ["hel", "", "lo, w", "orld"]
  print (t, L.toChunks t, L.length t)
  print (ch (L.pack (replicate 100000 1)), ch (L.replicate 100000 1), ch (LC.pack (replicate 40000 'a')))
  print (ch (L.fromStrict (B.replicate 100000 1)), ch (L.take 5 (L.cycle t)), ch (L.append t t))
  print (ch (L.cons 1 t), ch (L.cons' 1 t), ch (L.snoc t 1))
  print (ch (L.map (+ 1) t), ch (L.reverse t), ch (L.intersperse 1 t))
  print (ch (L.unfoldr (\x -> if x > 40000 then Nothing else Just (1, x + 1)) (0 :: Int)), ch (L.take 70000 (L.iterate (+ 1) 0)), ch (L.take 70000 (L.repeat 1)))
  print ((L.drop 4 t, L.splitAt 4 t, L.takeEnd 5 t), L.dropEnd 5 t)
  print ((L.takeWhile (/= 119) t, L.dropWhile (/= 119) t, L.takeWhileEnd (/= 119) t), L.dropWhileEnd (/= 119) t)
  print ((L.span (/= 119) t, L.break (== 111) t, L.spanEnd (/= 119) t), L.breakEnd (== 108) t)
  print ((L.split 108 t, L.splitWith (== 111) t, L.group "aabbb"), L.groupBy (<) t)
  print (L.inits "ab", L.tails t, L.intercalate ", " [t, "x"])
  print ((L.stripPrefix "hell" t, L.stripSuffix "orld" t, L.isPrefixOf "hello" t), L.isSuffixOf "world" t)
  print ((L.index t 4, t L.!? 40, L.elemIndex 111 t), L.elemIndexEnd 111 t)
  print ((L.elemIndices 108 t, L.findIndex (> 111) t, L.findIndexEnd (> 111) t), L.count 108 t)
  print ((L.zip "ab" "cde", L.zipWith (+) "ab" "cde", L.packZipWith max "adc" "bbb"), L.transpose ["abc", "d"])
  print (L.foldl' (\a x -> a * 3 + fromIntegral x) (0 :: Int) t, L.foldr (:) [] t)
  print ((L.foldl1 max t, L.foldr1 min t, L.maximum t), L.minimum t)
  print ((L.uncons t, L.unsnoc t, L.head t), L.last t)
  print ((L.tail t, L.init t, L.null ""), L.filter (> 108) t)
  print ((L.partition (> 108) t, L.find (> 108) t, L.any (> 200) t), L.all (> 2) t)
  print (L.mapAccumL (\a x -> (a + 1, x)) (0 :: Int) t, L.mapAccumR (\a x -> (a + 1, x)) (0 :: Int) t)
  print (L.scanl max 33 "abc", L.scanr max 33 "abc", L.concatMap (\w -> L.pack [w, w]) t)
  print ((t == "hello, world", compare t "hello", L.concat [t, t]), mconcat [t, "a"])
  print (L.compareLength t 3, True, L.toStrict t)
  err (L.head ""); err (L.last ""); err (L.tail ""); err (L.maximum ""); err (L.index t 50); err (L.index t (-1)); err (L.cycle "")
  print ((LC.lines (LC.fromChunks ["a\nb", "c\n", "\nd"]), LC.words " a b  c", LC.unlines ["a", "b"]), LC.unwords ["a", "b"])
  print (LC.readInt (LC.fromChunks ["-1", "2x"]), LC.readInteger "+123456789012345678901 ", LC.readInt "")
  print (LC.zipWith (,) "ab" "cd", LC.elemIndex 'w' t, LC.span (/= 'w') t)
  print (take 3 (L.unpack (L.cycle "ab")), L.foldlChunks (\n c -> n + B.length c) 0 t)
  let s = Sh.pack [65, 66, 67, 66]
  print ((s, Sh.length s, Sh.unpack (Sh.map (+ 1) s)), (Sh.fromShort s, Sh.toShort "abc"))
  print ((Sh.reverse s, Sh.take 2 s, Sh.drop 2 s), (Sh.split 66 s, Sh.elemIndex 66 s))
  print ((Sh.breakSubstring (Sh.pack [67]) s, Sh.filter (> 65) s, Sh.uncons s), (Sh.unsnoc s, Sh.index s 1))
  print ((Sh.intercalate (Sh.pack [45]) [s, s], compare s (Sh.pack [65, 67]), s <> s), Sh.isInfixOf (Sh.pack [66, 67]) s)
  err (Sh.head Sh.empty); err (Sh.index s 9)
