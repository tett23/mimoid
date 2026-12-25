-- Reading numbers from lazy text (ADR 0198), after Data.Text.Lazy.Read of text 2.1.3 (see NOTICE).
module Data.Text.Lazy.Read
  ( Reader
  , decimal
  , hexadecimal
  , signed
  , rational
  , double
  ) where

import Data.Char (digitToInt, isDigit, isHexDigit)
import qualified Data.Text as S
import Data.Text.Internal.Lazy (Text (..))
import qualified Data.Text.Lazy as T

type Reader a = Text -> Either String (a, Text)

decimal :: Integral a => Reader a
decimal txt
    | T.null h  = Left "input does not start with a digit"
    | otherwise = Right (T.foldl' go 0 h, t)
  where (h, t)  = spanAscii isDigit txt
        go n d = (n * 10 + fromIntegral (digitToInt d))

hexadecimal :: Integral a => Reader a
hexadecimal txt
    | h == T.pack "0x" || h == T.pack "0X" = hex t
    | otherwise              = hex txt
 where (h,t) = T.splitAt 2 txt

hex :: Integral a => Reader a
hex txt
    | T.null h  = Left "input does not start with a hexadecimal digit"
    | otherwise = Right (T.foldl' go 0 h, t)
  where (h, t)  = spanAscii isHexDigit txt
        go n d = (n * 16 + fromIntegral (digitToInt d))

signed :: Num a => Reader a -> Reader a
signed f = runP (signa (P f))

rational :: Fractional a => Reader a
rational = floaty $ \real frac fracDenom power ->
  if abs power < 1000
  then fromRational ((fromInteger real + fromInteger frac / fromInteger fracDenom) * (10 ^^ power))
  else fromRational (fromInteger real + fromInteger frac / fromInteger fracDenom) * (10 ^^ power)

double :: Reader Double
double = floaty $ \real frac fracDenom power ->
                   (fromInteger real +
                   fromInteger frac / fromInteger fracDenom) * (10 ^^ power)

signa :: Num a => Parser a -> Parser a
signa p = do
  sign <- perhaps ('+') $ char (\c -> c == '-' || c == '+')
  if sign == '+' then p else negate <$> p

char :: (Char -> Bool) -> Parser Char
char p = P $ \t -> case T.uncons t of
  Just (c, rest) | p c -> Right (c, rest)
  _ -> Left "character does not match"

floaty :: Fractional a => (Integer -> Integer -> Integer -> Int -> a) -> Reader a
floaty f = runP $ do
  sign <- perhaps ('+') $ char (\c -> c == '-' || c == '+')
  real <- P decimal
  T fraction fracDigits <- perhaps (T 0 0) $ do
    _ <- char (== '.')
    digits <- P $ \t -> Right (let (hd, _) = spanAscii isDigit t in fromIntegral (T.length hd), t)
    n <- P decimal
    return $ T n digits
  let e c = c == 'e' || c == 'E'
  power <- perhaps 0 (char e >> signa (P decimal) :: Parser Int)
  let n = if fracDigits == 0
          then if power == 0
               then fromInteger real
               else fromInteger real * (10 ^^ power)
          else f real fraction (10 ^ fracDigits) power
  return $! if sign == '+'
            then n
            else -n

newtype Parser a = P {runP :: Reader a}

instance Functor Parser where
  fmap f m = m >>= return . f

instance Applicative Parser where
  pure a = P (\t -> Right (a, t))
  mf <*> m = mf >>= \f -> m >>= return . f

instance Monad Parser where
  m >>= k = P (\t -> either Left (\(a, rest) -> runP (k a) rest) (runP m t))

-- The integer of the digits after the point, and their number.
data T = T !Integer !Int

perhaps :: a -> Parser a -> Parser a
perhaps def m = P (\t -> either (const (Right (def, t))) Right (runP m t))

-- As in the text package, the first part has a chunk, which can be empty, unless the text is
-- empty. So `decimal` of a text that starts with another character is 0.
spanAscii :: (Char -> Bool) -> Text -> (Text, Text)
spanAscii _ Empty = (Empty, Empty)
spanAscii p (Chunk t ts) = case S.span p t of
  (a, b)
    | S.null b -> case spanAscii p ts of (as, bs) -> (Chunk t as, bs)
    | otherwise -> (Chunk a Empty, Chunk b ts)
