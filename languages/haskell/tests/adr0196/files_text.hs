  writeFile "a.txt" "one\n\x3042"
  appendFile "a.txt" "two\n"
  readFile "a.txt" >>= putStr
  TIO.writeFile "t.txt" (T.pack "\xE9")
  TIO.appendFile "t.txt" (T.pack "!")
  TIO.readFile "t.txt" >>= TIO.putStrLn
  BS.writeFile "b.bin" (BS.pack [0x61, 0xFF, 0x62])
  report "invalid bytes" (readFile "b.bin" >>= putStr)
  report "invalid bytes of a handle" (withFile "b.bin" ReadMode hGetContents' >>= putStr)
  roundtrip <- mkTextEncoding "UTF-8//ROUNDTRIP"
  s <- withFile "b.bin" ReadMode (\h -> hSetEncoding h roundtrip >> hGetContents' h)
  print s
  s' <- withBinaryFile "b.bin" ReadMode hGetContents'
  print s'
  withFile "c.bin" WriteMode (\h -> hSetEncoding h roundtrip >> hPutStr h s)
  BS.readFile "c.bin" >>= print
  BS.writeFile "cut.txt" (BS.pack [0xE3, 0x81])
  report "cut" (TIO.readFile "cut.txt" >>= TIO.putStr)
