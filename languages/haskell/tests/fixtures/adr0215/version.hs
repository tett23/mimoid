module Main where
import Data.List (sort)
import Data.Version

main :: IO ()
main = do
  print (Version [1] ["a", "b"] == Version [1] ["b", "a"], Version [1] ["a"] == Version [1] [])
  print (Version [2, 1] [] > Version [2, 0] [], Version [1, 2, 3] [] > Version [1, 2, 2] [])
  print (compare (Version [1] ["a"]) (Version [1] ["b"]), compare (makeVersion [1]) (makeVersion [1, 0]))
  putStrLn (showVersion (Version [1, 2] ["x"]))
  putStrLn (showVersion (Version [] []) ++ "|" ++ showVersion (Version [0, 1, 0, 0] ["a", "b"]))
  print (Version [1, 2] ["x"])
  print (Just (makeVersion [1, 2]))
  print (versionBranch (makeVersion [3, 4]), versionTags (Version [] ["t"]))
  print (map showVersion (sort [makeVersion [1, 10], makeVersion [1, 9], makeVersion [1]]))
