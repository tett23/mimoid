-- The functions that read the environment, without the variables or with empty ones.
import Control.Exception (IOException, try)
import Data.List (isInfixOf)
import System.Directory

main :: IO ()
main = do
  getTemporaryDirectory >>= putStrLn
  home <- getHomeDirectory
  print (take 1 home == "/", home /= "/h")
  xdg <- getXdgDirectory XdgCache "a"
  print (xdg == home ++ "/.cache/a")
  mapM getXdgDirectoryList [XdgDataDirs, XdgConfigDirs] >>= print
  r <- try (findExecutable "sh")
  putStrLn (case r of
    Left e -> if "does not exist" `isInfixOf` show (e :: IOException) then "does not exist" else show e
    Right found -> show found)
