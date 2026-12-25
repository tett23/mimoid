module Main where

import qualified Data.ByteString as B
import Data.Text (Text)
import qualified Data.Text as T
import Data.Text.Encoding (decodeUtf8', encodeUtf8)
import qualified Data.Text.Lazy as L
import qualified Data.Text.Lazy.Builder as LB
import qualified Data.Text.Lazy.Encoding as LE
import qualified Data.ByteString.Lazy as BL

bad :: Char
bad = '\xD912'

isGood :: B.ByteString -> Bool
isGood = either (const False) (const True) . decodeUtf8'

main :: IO ()
main = do
  let t = T.pack "a\233\12354\128512"
      texts =
        [ T.pack [bad, 'a'], T.singleton bad, T.cons bad t, T.snoc t bad, T.map (const bad) t
        , T.replicate 3 (T.singleton bad), T.scanl (\_ _ -> bad) 'a' t
        , T.unfoldrN 3 (\s -> Just (bad, s)) 'a', T.zipWith (\_ _ -> bad) t t
        , T.justifyLeft 9 bad t, T.center 9 bad t, snd (T.mapAccumL (\s _ -> (s, bad)) 'a' t)
        ]
      lazies =
        [ L.pack [bad, 'a'], L.cons bad (L.fromStrict t), L.map (const bad) (L.fromStrict t)
        , L.iterate (const bad) bad, L.unfoldr (const (Just (bad, ()))) (), L.repeat bad
        , LB.toLazyText (LB.singleton bad <> LB.fromString [bad, 'z'])
        ]
  print (map (T.count (T.singleton '\xFFFD')) texts)
  print (all (isGood . encodeUtf8) texts)
  print (map (L.unpack . L.take 3) lazies)
  print (all (isGood . BL.toStrict . LE.encodeUtf8 . L.take 100) lazies)
