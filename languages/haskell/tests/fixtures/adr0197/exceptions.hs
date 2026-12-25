import Control.Exception (toException, try)
import Data.Void (Void)

caught :: IOError -> String
caught e = "caught " ++ show e

main :: IO ()
main = do
  r <- try (ioError (userError "u")) :: IO (Either IOError ())
  putStrLn (either caught show r)
  print (length [toException (undefined :: Void)])
