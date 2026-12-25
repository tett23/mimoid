  r <- try (withFile "w.txt" WriteMode (\x -> hPutStr x "partial" >> throwIO Stop))
  print (either (\Stop -> "stopped") (\() -> "no exception") r)
  report "open after an exception" (openAndClose AppendMode "w.txt")
  readFile "w.txt" >>= putStrLn
