module Main where
import Data.Char

main :: IO ()
main = do
  print ['\0' .. '\300']
  mapM_ print ['\0' .. '\160']
  print "\DEL\SO\&H\200\&1\SOH\SO\&\&x\"'"
  print ('\'', "'", '"', "\"", '\1114111', "\1234\&5a")
  putStrLn (showLitChar '\'' (showLitChar '"' (showLitChar '\SO' "H")))
  putStrLn (concatMap (\c -> showLitChar c "") ("\200" ++ "1" ++ "é\n"))
  mapM_ (print . lexLitChar) inputs
  mapM_ (print . readLitChar) inputs
  print (map (readLitChar . (`showLitChar` "1H")) ['\0' .. '\300'] == [[(c, "1H")] | c <- ['\0' .. '\300']])
  where
    inputs =
      [ "", "abc", "\\nHello", "\\", "\\&a", "\\q", "\\\\\\&\\&x", "a\\&\\&b", "\\SOHx", "\\SOx", "\\SO\\&H"
      , "\\DELa", "\\SPa", "\\NUL", "\\DC3", "\\DC5", "\\1234x", "\\1114111", "\\1114112", "\\99999999999999999999999"
      , "\\x41g", "\\X4a", "\\o101", "\\O78", "\\x", "\\^A", "\\^a", "\\^", "\\^\\\\", "\\\"", "\\'", "\\0065" ]
