module Main where
import Data.Version (showVersion)
import Paths_my_pkg

main :: IO ()
main = do
  print version
  putStrLn (showVersion version)
  mapM_ (>>= putStrLn) [getBinDir, getLibDir, getDynLibDir, getDataDir, getLibexecDir, getSysconfDir]
  mapM_ (\f -> getDataFileName f >>= putStrLn) ["d.txt", "", "a/b.txt"]
