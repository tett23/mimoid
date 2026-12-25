module Main where
import Data.Version
import Text.ParserCombinators.ReadP (readP_to_S)

main :: IO ()
main = do
  mapM_ (print . readP_to_S parseVersion) ["1.2-x", "1", "1.10.3", "0.1-a-b2 z", "", "x", "1."]
  print [v | (v, "") <- readP_to_S parseVersion "1.2-x"]
  print (read "Version {versionBranch = [1,2], versionTags = [\"x\"]}" :: Version)
  print (reads " (Version{versionBranch=[],versionTags=[]}) y" :: [(Version, String)])
  print (length (reads "Version [1] []" :: [(Version, String)]))
  print (read (show [makeVersion [1, 2], Version [3] ["t"]]) == [makeVersion [1, 2], Version [3] ["t"]])
