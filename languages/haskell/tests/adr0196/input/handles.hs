import System.IO
main = do
  hSetBinaryMode stdin True
  c <- getChar
  l <- getLine
  s <- getContents
  print (c, l, s)
  writeFile "e.tmp" "one\ntwo\n\955x"
  h <- openFile "e.tmp" ReadMode
  a <- hGetLine h
  b <- hGetChar h
  rest <- hGetContents h
  putStrLn (a ++ [b] ++ rest)
  withFile "e.tmp" ReadMode (\h -> hGetContents h >>= putStrLn . take 3)
  h <- openFile "e.tmp" ReadMode
  s <- hGetContents h
  hClose h
  print s
  hGetLine h >>= putStrLn
