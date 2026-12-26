import System.IO
import System.IO.Error
main = do
  r <- tryIOError getChar
  print (either isEOFError (const False) r)
  r <- tryIOError getLine
  print (either isEOFError (const False) r)
  s <- getContents
  print s
  getLine >>= putStrLn
