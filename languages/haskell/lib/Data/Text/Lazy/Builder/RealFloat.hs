{-# LANGUAGE OverloadedStrings #-}
-- Floating point numbers in builders of lazy text (ADR 0198), after
-- Data.Text.Lazy.Builder.RealFloat of text 2.1.3 (see NOTICE).
module Data.Text.Lazy.Builder.RealFloat
  ( FPFormat (..)
  , realFloat
  , formatRealFloat
  ) where

import qualified Data.Text as T
import Data.Text.Lazy.Builder
import Data.Text.Lazy.Builder.Int (decimal)
import GHC.Float (floatToDigits, roundTo)

data FPFormat = Exponent | Fixed | Generic deriving (Enum, Show, Bounded)

i2d :: Int -> Char
i2d n = prim'chr (48 + n)

realFloat :: (RealFloat a) => a -> Builder
realFloat x = formatRealFloat Generic Nothing x

formatRealFloat :: (RealFloat a) =>
                   FPFormat
                -> Maybe Int
                -> a
                -> Builder
formatRealFloat fmt decs x
   | isNaN x                   = "NaN"
   | isInfinite x              = if x < 0 then "-Infinity" else "Infinity"
   | x < 0 || isNegativeZero x = singleton '-' <> doFmt fmt (floatToDigits 10 (-x))
   | otherwise                 = doFmt fmt (floatToDigits 10 x)
 where
  doFmt format (is, e) =
    let ds = map i2d is in
    case format of
     Generic ->
      doFmt (if e < 0 || e > 7 then Exponent else Fixed)
            (is,e)
     Exponent ->
      case decs of
       Nothing ->
        let show_e' = decimal (e-1) in
        case ds of
          "0"     -> "0.0e0"
          [d]     -> singleton d <> ".0e" <> show_e'
          (d:ds') -> singleton d <> singleton '.' <> fromString ds' <> singleton 'e' <> show_e'
          []      -> error "formatRealFloat/doFmt/Exponent/Nothing: []"
       Just dec ->
        let dec' = max dec 1 in
        case is of
         [0] -> "0." <> fromText (T.replicate dec' "0") <> "e0"
         _ ->
          let (ei,is') = roundTo 10 (dec'+1) is
              is'' = map i2d (if ei > 0 then init is' else is')
          in case is'' of
               [] -> error "formatRealFloat/doFmt/Exponent/Just: []"
               (d:ds') -> singleton d <> singleton '.' <> fromString ds' <> singleton 'e' <> decimal (e-1+ei)
     Fixed ->
      let
       mk0 ls = case ls of { "" -> "0" ; _ -> fromString ls}
      in
      case decs of
       Nothing
          | e <= 0    -> "0." <> fromText (T.replicate (-e) "0") <> fromString ds
          | otherwise ->
             let
                f 0 s    rs  = mk0 (reverse s) <> singleton '.' <> mk0 rs
                f n s    ""  = f (n-1) ('0':s) ""
                f n s (r:rs) = f (n-1) (r:s) rs
             in
                f e "" ds
       Just dec ->
        let dec' = max dec 0 in
        if e >= 0 then
         let
          (ei,is') = roundTo 10 (dec' + e) is
          (ls,rs)  = splitAt (e+ei) (map i2d is')
         in
         mk0 ls <> (if null rs then "" else singleton '.' <> fromString rs)
        else
         let (ei,is') = roundTo 10 dec' (replicate (-e) 0 ++ is)
             is'' = map i2d (if ei > 0 then is' else 0:is')
         in case is'' of
              [] -> error "formatRealFloat/doFmt/Fixed: []"
              (d:ds') -> singleton d <> (if null ds' then "" else singleton '.' <> fromString ds')
