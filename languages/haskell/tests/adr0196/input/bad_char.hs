import Control.Exception (IOException, try)

main :: IO ()
main = do
  r <- try getChar
  putStrLn (either (\e -> show (e :: IOException)) show r)
