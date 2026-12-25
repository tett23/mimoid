{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.ByteString as B
import qualified Data.ByteString.Char8 as C
import qualified Data.ByteString.Internal as I
import qualified Data.ByteString.Unsafe as U
import Control.Exception
import Data.Word
import Data.Int

err :: Show a => a -> IO ()
err x = do
  r <- try (evaluate (length (show x)))
  case r of
    Left (ErrorCall m) -> putStrLn (head (lines m))
    Right n -> putStrLn ("no error " ++ show n)

main :: IO ()
main = do
  let b = B.pack [3, 1, 2, 1]
      t = "hello, world" :: B.ByteString
  print (B.all (> 0) b, B.any (> 2) b, B.elemIndices 1 b)
  print (B.findIndex (== 2) b, B.findIndexEnd (== 1) b, B.elemIndexEnd 9 b)
  print (B.foldl' (+) 0 b, B.foldl (-) 0 b, B.foldr (-) 0 b)
  print (B.foldr' (:) [] b, B.foldl1 (-) b, B.foldr1 (-) b)
  print (B.foldl1' (-) b, B.foldr1' (-) b, B.index b 2)
  print (B.unpack (B.replicate 3 7), B.replicate (-1) 7, B.singleton 65)
  print (B.unpack (B.sort b), B.sort t, B.sort "")
  print (B.uncons t, B.unsnoc t, B.uncons "")
  print (B.breakEnd (== 32) t, B.spanEnd (/= 32) t, B.span (/= 44) t)
  print (B.split 108 t, B.splitWith (== 1) B.empty, B.splitWith (== 111) t)
  print (B.group "aabccc", B.groupBy (<) "abcabd", B.group "")
  print (B.intercalate ", " [t, "x", ""], B.intercalate "x" [], B.isInfixOf "o, w" t)
  print (B.stripSuffix "ld" t, B.stripPrefix "hell" t, B.stripSuffix "x" t)
  print (B.tails "abc", B.inits "abc", B.tails "")
  print (B.zip "ab" "xyz", B.zipWith (+) b b, B.packZipWith max "adc" "bbbb")
  print (B.unfoldrN 3 (\x -> Just (x, x + 1)) 65, B.unfoldrN 9 (\x -> if x > 70 then Nothing else Just (x, x + 1)) 65)
  print (B.unfoldr (\x -> if x > 122 then Nothing else Just (fromIntegral (x :: Int), x + 1)) 60)
  print (B.mapAccumL (\a x -> (a + fromIntegral x, x + 1)) (0 :: Int) t, B.mapAccumR (\a x -> (a + 1, x - fromIntegral a)) (0 :: Int) "bcd")
  print (B.transpose ["abc", "d", "ef"], b B.!? 9, b B.!? 1)
  print (B.scanl max 97 "bca", B.scanl1 max "bcad", B.scanr max 97 "bca")
  print (B.scanr1 max "acb", B.scanl1 max "", B.map (+ 1) "abc")
  print (B.reverse t, B.intersperse 45 "abc", B.intersperse 45 "a")
  print (B.take 3 t, B.takeEnd 3 t, B.dropEnd 3 t)
  print (B.takeEnd (-1) t, B.dropEnd 99 t, B.takeEnd 99 t)
  print (B.takeWhile (/= 108) t, B.takeWhileEnd (/= 108) t, B.dropWhileEnd (/= 108) t)
  print (B.dropWhile (/= 108) t, B.splitAt 5 t, B.splitAt 99 t)
  print (B.partition (> 108) t, B.filter (> 108) t, B.find (> 108) t)
  print (B.breakSubstring "wor" t, B.breakSubstring "" t, B.breakSubstring "zz" t)
  print (B.concatMap (\w -> B.pack [w, w]) "abc", B.concat ["a", "", "b"], B.count 108 t)
  print (B.maximum t, B.minimum t, B.elem 108 t)
  print (B.isSuffixOf "ld" t, B.isPrefixOf "x" t, B.snoc (B.cons 65 t) 66)
  print (B.head t, B.last t, B.init "ab")
  print (map B.isValidUtf8 [t, "\xC3\xA9", "\xC0\x80", "\xE0\x80\x80", "\xED\xA0\x80", "\xF4\x90\x80\x80", "\xF0\x9F\x98\x80", "\xC3", "\x80"])
  print (compare ("ab" :: B.ByteString) "b", mconcat ["a", "b" :: B.ByteString])
  err (B.head ""); err (B.last ""); err (B.tail ""); err (B.init ""); err (B.maximum ""); err (B.foldr1 max "")
  err (B.index b 5); err (B.index b (-1)); err (B.minimum ""); err (B.foldl1' max "")
  print (C.readInt "-12a", C.readInt "99999999999999999999", C.readInteger "+12")
  print (C.strip " a \t", C.readInt "x", C.readInt "-9223372036854775808z")
  print (C.readInt "9223372036854775808", C.readInt "+", C.readWord8 "255 ")
  print (C.readWord8 "256", C.readInt8 "-128", C.readInt8 "128")
  print (C.readInteger "123456789012345678901234567890123456789012345678901234567890x", C.readNatural "0012", C.readNatural "-1")
  print (C.pack "a\955", C.lines "a\nb\n\nc", C.words " a  b \t c")
  print (C.unlines ["x", "y"], C.unwords ["a", "", "b"], C.lines "")
  print (C.zipWith (,) "ab" "cd", C.unzip [('a', 'b'), ('c', 'd')], C.findIndices (== 'l') t)
  print (C.break (== ' ') t, C.span (/= ' ') t, C.index t 4)
  print (C.dropSpace "  a ", C.elemIndex 'w' t, C.foldr (:) "" t)
  print (I.c2w 'a', I.w2c 200, I.isSpaceWord8 160)
  print (I.packUptoLenBytes 2 [65, 66, 67], I.packUptoLenBytes 5 [65], I.packUptoLenChars 1 "xyz")
  print (U.unsafeLast t, U.unsafeInit t, U.unsafeTake 2 (U.unsafeDrop 1 t))
