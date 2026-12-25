{-# LANGUAGE RankNTypes #-}
-- Text.ParserCombinators.ReadP (ADR 0197), from ghc-internal 9.1003.0.
-- The types and the conversions are in the Prelude, whose class Read needs them.
module Text.ParserCombinators.ReadP
  (
  ReadP,
  get,
  look,
  (+++),
  (<++),
  gather,
  pfail,
  eof,
  satisfy,
  char,
  string,
  munch,
  munch1,
  skipSpaces,
  choice,
  count,
  between,
  option,
  optional,
  many,
  many1,
  skipMany,
  skipMany1,
  sepBy,
  sepBy1,
  endBy,
  endBy1,
  chainr,
  chainl,
  chainl1,
  chainr1,
  manyTill,
  ReadS,
  readP_to_S,
  readS_to_P
  ) where

import Data.Char (isSpace)
import GHC.Internal.Base (Alternative (empty, (<|>)), MonadPlus)
import Prelude

infixr 5 +++, <++

ap :: Monad m => m (a -> b) -> m a -> m b
ap mf mx = mf >>= \f -> mx >>= \x -> return (f x)

instance Functor Prim'P where
  fmap f p = p >>= \x -> return (f x)

instance Applicative Prim'P where
  pure x = Prim'Result x Prim'Fail
  (<*>) = ap

instance MonadPlus Prim'P

instance Monad Prim'P where
  (Prim'Get f)         >>= k = Prim'Get (\c -> f c >>= k)
  (Prim'Look f)        >>= k = Prim'Look (\s -> f s >>= k)
  Prim'Fail            >>= _ = Prim'Fail
  (Prim'Result x p)    >>= k = k x <|> (p >>= k)
  (Prim'Final (r:|rs)) >>= k = prim'final [ys' | (x,s) <- (r:rs), ys' <- prim'run (k x) s]

instance MonadFail Prim'P where
  fail _ = Prim'Fail

instance Alternative Prim'P where
  empty = Prim'Fail

  Prim'Get f1     <|> Prim'Get f2     = Prim'Get (\c -> f1 c <|> f2 c)

  Prim'Result x p <|> q          = Prim'Result x (p <|> q)
  p          <|> Prim'Result x q = Prim'Result x (p <|> q)

  Prim'Fail       <|> p          = p
  p          <|> Prim'Fail       = p

  Prim'Final r       <|> Prim'Final t = Prim'Final (r <> t)
  Prim'Final (r:|rs) <|> Prim'Look f  = Prim'Look (\s -> Prim'Final (r:|(rs ++ prim'run (f s) s)))
  Prim'Final (r:|rs) <|> p       = Prim'Look (\s -> Prim'Final (r:|(rs ++ prim'run p s)))
  Prim'Look f        <|> Prim'Final r = Prim'Look (\s -> Prim'Final (case prim'run (f s) s of
                                []     -> r
                                (x:xs) -> (x:|xs) <> r))
  p             <|> Prim'Final r = Prim'Look (\s -> Prim'Final (case prim'run p s of
                                []     -> r
                                (x:xs) -> (x:|xs) <> r))

  Prim'Look f     <|> Prim'Look g     = Prim'Look (\s -> f s <|> g s)
  Prim'Look f     <|> p          = Prim'Look (\s -> f s <|> p)
  p          <|> Prim'Look f     = Prim'Look (\s -> p <|> f s)

instance Functor ReadP where
  fmap h (Prim'ReadP f) = Prim'ReadP (\k -> f (k . h))

instance Applicative ReadP where
    pure x = Prim'ReadP (\k -> k x)
    (<*>) = ap

instance Monad ReadP where
  Prim'ReadP m >>= f = Prim'ReadP (\k -> m (\a -> case f a of Prim'ReadP m' -> m' k))

instance MonadFail ReadP where
  fail _    = Prim'ReadP (\_ -> Prim'Fail)

instance Alternative ReadP where
  empty = pfail
  (<|>) = (+++)

instance MonadPlus ReadP

get :: ReadP Char
get = Prim'ReadP Prim'Get

look :: ReadP String
look = Prim'ReadP Prim'Look

pfail :: ReadP a
pfail = Prim'ReadP (\_ -> Prim'Fail)

(+++) :: ReadP a -> ReadP a -> ReadP a
Prim'ReadP f1 +++ Prim'ReadP f2 = Prim'ReadP (\k -> f1 k <|> f2 k)

(<++) :: ReadP a -> ReadP a -> ReadP a
Prim'ReadP f0 <++ q =
  do s <- look
     probe (f0 return) s (0 :: Int)
 where
  probe (Prim'Get f)        (c:s) n = probe (f c) s (n+1)
  probe (Prim'Look f)       s     n = probe (f s) s n
  probe p@(Prim'Result _ _) _     n = discard n >> Prim'ReadP (p >>=)
  probe (Prim'Final r)      _     _ = Prim'ReadP (Prim'Final r >>=)
  probe _              _     _ = q

  discard 0 = return ()
  discard n  = get >> discard (n-1)

gather :: ReadP a -> ReadP (String, a)
gather (Prim'ReadP m)
  = Prim'ReadP (\k -> gath id (m (\a -> return (\s -> k (s,a)))))
 where
  gath :: (String -> String) -> Prim'P (String -> Prim'P b) -> Prim'P b
  gath l (Prim'Get f)      = Prim'Get (\c -> gath (l.(c:)) (f c))
  gath _ Prim'Fail         = Prim'Fail
  gath l (Prim'Look f)     = Prim'Look (\s -> gath l (f s))
  gath l (Prim'Result k p) = k (l []) <|> gath l p
  gath _ (Prim'Final _)    = errorWithoutStackTrace "do not use readS_to_P in gather!"

satisfy :: (Char -> Bool) -> ReadP Char
satisfy p = do c <- get; if p c then return c else pfail

char :: Char -> ReadP Char
char c = satisfy (c ==)

eof :: ReadP ()
eof = do { s <- look
         ; if null s then return ()
                     else pfail }

string :: String -> ReadP String
string this = do s <- look; scan this s
 where
  scan []     _               = return this
  scan (x:xs) (y:ys) | x == y = do _ <- get; scan xs ys
  scan _      _               = pfail

munch :: (Char -> Bool) -> ReadP String
munch p =
  do s <- look
     scan s
 where
  scan (c:cs) | p c = do _ <- get; s <- scan cs; return (c:s)
  scan _            = return ""

munch1 :: (Char -> Bool) -> ReadP String
munch1 p =
  do c <- get
     if p c then do s <- munch p; return (c:s)
            else pfail

choice :: [ReadP a] -> ReadP a
choice []     = pfail
choice [p]    = p
choice (p:ps) = p +++ choice ps

skipSpaces :: ReadP ()
skipSpaces =
  do s <- look
     skip s
 where
  skip (c:s) | isSpace c = do _ <- get; skip s
  skip _                 = return ()

count :: Int -> ReadP a -> ReadP [a]
count n p = sequence (replicate n p)

between :: ReadP open -> ReadP close -> ReadP a -> ReadP a
between open close p = do _ <- open
                          x <- p
                          _ <- close
                          return x

option :: a -> ReadP a -> ReadP a
option x p = p +++ return x

optional :: ReadP a -> ReadP ()
optional p = (p >> return ()) +++ return ()

many :: ReadP a -> ReadP [a]
many p = return [] +++ many1 p

many1 :: ReadP a -> ReadP [a]
many1 p = liftA2 (:) p (many p)

skipMany :: ReadP a -> ReadP ()
skipMany p = many p >> return ()

skipMany1 :: ReadP a -> ReadP ()
skipMany1 p = p >> skipMany p

sepBy :: ReadP a -> ReadP sep -> ReadP [a]
sepBy p sep = sepBy1 p sep +++ return []

sepBy1 :: ReadP a -> ReadP sep -> ReadP [a]
sepBy1 p sep = liftA2 (:) p (many (sep >> p))

endBy :: ReadP a -> ReadP sep -> ReadP [a]
endBy p sep = many (do x <- p ; _ <- sep ; return x)

endBy1 :: ReadP a -> ReadP sep -> ReadP [a]
endBy1 p sep = many1 (do x <- p ; _ <- sep ; return x)

chainr :: ReadP a -> ReadP (a -> a -> a) -> a -> ReadP a
chainr p op x = chainr1 p op +++ return x

chainl :: ReadP a -> ReadP (a -> a -> a) -> a -> ReadP a
chainl p op x = chainl1 p op +++ return x

chainr1 :: ReadP a -> ReadP (a -> a -> a) -> ReadP a
chainr1 p op = scan
  where scan   = p >>= rest
        rest x = do f <- op
                    y <- scan
                    return (f x y)
                 +++ return x

chainl1 :: ReadP a -> ReadP (a -> a -> a) -> ReadP a
chainl1 p op = p >>= rest
  where rest x = do f <- op
                    y <- p
                    rest (f x y)
                 +++ return x

manyTill :: ReadP a -> ReadP end -> ReadP [a]
manyTill p end = scan
  where scan = (end >> return []) <++ (liftA2 (:) p scan)
