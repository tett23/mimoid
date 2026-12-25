  writeFile "a.txt" "one"
  h <- openFile "a.txt" ReadMode
  print h
  report "write to a reader" (hPutStr h "q")
  hClose h
  hClose h
  report "read a closed file" (hGetContents' h >>= putStr)
  w <- openFile "w.txt" WriteMode
  hPutStr w "kept"
  report "read a writer" (BS.hGetSome w 1 >>= print)
  report "open again to read" (openAndClose ReadMode "w.txt")
  report "open again to write" (openAndClose WriteMode "w.txt")
  hClose w
  report "write to a closed file" (hPutStr w "q")
  readFile "w.txt" >>= putStrLn
  r1 <- openFile "w.txt" ReadMode
  r2 <- openFile "w.txt" ReadMode
  report "write to a file that is read" (openAndClose AppendMode "w.txt")
  hClose r1 >> hClose r2
  withFile "w.txt" ReadWriteMode (\x -> BS.hGetSome x 2 >>= print)
