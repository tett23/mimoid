main = do
  s <- getContents
  print (length (takeWhile (/= '!') s))
  putStrLn s
