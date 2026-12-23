{-# LANGUAGE LambdaCase #-}
{-# LANGUAGE OverloadedStrings #-}

-- | Writing parses as JSON (ADR 0105): the lossless syntax tree, the syntax
-- errors and the value of the start rule, as @peg-hs parse --format json@
-- writes them. Only writing: there is no parser of JSON here.
--
-- The compiled parser of @peg-hs parse@ and the interpreter of peg-grammar
-- both call 'parseResultJson', so that the two write the same JSON:
--
-- @
-- case parseSyntaxRecover src of
--   (tree, errs) -> TIO.putStrLn (renderJson (parseResultJson nameOfSyntaxKind tree errs Nothing))
-- @
--
-- A position is an object of @offset@ (in UTF-8 bytes, from 0), @line@
-- (from 1, only LF starts a line) and @column@ (from 1, in code points; a
-- tab is one column whatever @%tabstop@ says).
module Peg.Runtime.Json
  ( -- * Values
    Json (..)
  , renderJson
    -- * Parses
  , parseResultJson
  , syntaxJson
  , syntaxErrorJson
  , expectedJson
    -- * Values of generated types (used by generated code)
  , constructorJson
  , nullJson
  , arrayJson
  , maybeJson
  ) where

import Data.Char (ord)
import Data.Maybe (fromMaybe)
import qualified Data.Set as S
import Data.Text (Text)
import qualified Data.Text as T
import qualified Data.Text.Lazy as TL
import qualified Data.Text.Lazy.Builder as B
import Numeric (showHex)
import Peg.Runtime.Internal (Expected (..), Pos (..), SyntaxError (..), renderSyntaxError)
import Peg.Runtime.Syntax

-- | A JSON value to write. The members of an object are written in the
-- order of the list.
data Json
  = JNull
  | JBool !Bool
  | JNumber !Int
  | JString !Text
  | JArray [Json]
  | JObject [(Text, Json)]
  deriving (Eq, Show)

-- | Write a value on one line, without spaces and without a newline. In
-- strings, only @\"@, @\\@ and the control characters U+0000 to U+001F are
-- escaped: @\\n@, @\\r@ and @\\t@ in their short forms, the others as
-- @\\u00XX@. The other characters are written as they are.
--
-- @
-- renderJson (JObject [(\"a\", JArray [JNumber 1, JString \"x\\ty\"])]) == \"{\\\"a\\\":[1,\\\"x\\\\ty\\\"]}\"
-- @
renderJson :: Json -> Text
renderJson = TL.toStrict . B.toLazyText . go
  where
    go = \case
      JNull -> "null"
      JBool True -> "true"
      JBool False -> "false"
      JNumber n -> B.fromString (show n)
      JString s -> string s
      JArray vs -> "[" <> commas (map go vs) <> "]"
      JObject ms -> "{" <> commas [string k <> ":" <> go v | (k, v) <- ms] <> "}"
    commas [] = mempty
    commas (x : xs) = x <> mconcat (map ("," <>) xs)
    string s = "\"" <> runs s <> "\""
    -- Copy the runs of characters that need no escape as they are.
    runs s = case T.break needsEscape s of
      (plain, rest) -> B.fromText plain <> maybe mempty (\(c, more) -> escape c <> runs more) (T.uncons rest)
    needsEscape c = c == '"' || c == '\\' || ord c < 0x20
    escape = \case
      '"' -> "\\\""
      '\\' -> "\\\\"
      '\n' -> "\\n"
      '\r' -> "\\r"
      '\t' -> "\\t"
      c
        | ord c < 0x20 -> B.fromString ("\\u" <> replicate (4 - length (showHex (ord c) "")) '0' <> showHex (ord c) "")
        | otherwise -> B.singleton c

-- | The JSON of a recovering parse: an object of @cst@ (the root, as
-- 'syntaxJson'), @ast@ and @errors@ (as 'syntaxErrorJson', in the order
-- given). @ast@ is the value given when there are no errors, and @null@
-- otherwise or when 'Nothing' is given. The function names the kinds of
-- the tree, as the generated @nameOfSyntaxKind@.
parseResultJson :: (SyntaxKind -> Text) -> SyntaxNode -> [SyntaxError] -> Maybe Json -> Json
parseResultJson name root errs ast =
  JObject
    [ ("cst", syntaxJson name root)
    , ("ast", if null errs then fromMaybe JNull ast else JNull)
    , ("errors", JArray (map (syntaxErrorJson root) errs))
    ]

-- | A node and its descendants. A node is an object of @type@ (@\"rule\"@,
-- or @\"error\"@ for a node of 'errorKind'), @kind@ (the name of its kind),
-- @label@ (the binding that produced it, or @null@), @range@ and
-- @children@; a token is an object of @type@ (@\"token\"@), @kind@,
-- @label@, @range@ and @text@. A range is an object of @start@ and @end@,
-- the first position after the range.
--
-- The positions are counted in one pass over the tokens, from the start of
-- the node: give the root, whose start is the start of the input.
syntaxJson :: (SyntaxKind -> Text) -> SyntaxNode -> Json
syntaxJson name root = fst (nodeJson (syntaxPos root (fst (syntaxRange root))) root)
  where
    nodeJson start n =
      let (kids, end) = elements start (syntaxChildrenWithTokens n)
       in ( JObject
              [ ("type", JString (if syntaxKind n == errorKind then "error" else "rule"))
              , ("kind", JString (name (syntaxKind n)))
              , ("label", maybe JNull JString (syntaxLabel n))
              , ("range", rangeJson start end)
              , ("children", JArray kids)
              ]
          , end
          )
    elements pos = \case
      [] -> ([], pos)
      e : es ->
        let (j, pos') = element pos e
            (js, end) = elements pos' es
         in (j : js, end)
    element pos = \case
      NodeElement n -> nodeJson pos n
      TokenElement t ->
        let end = advance pos (tokenText t)
         in ( JObject
                [ ("type", JString "token")
                , ("kind", JString (name (tokenKind t)))
                , ("label", maybe JNull JString (tokenLabel t))
                , ("range", rangeJson pos end)
                , ("text", JString (tokenText t))
                ]
            , end
            )

-- The position after a text.
advance :: Pos -> Text -> Pos
advance = T.foldl' step
  where
    step (Pos o l c) ch
      | ch == '\n' = Pos (o + 1) (l + 1) 1
      | otherwise = Pos (o + utf8Length ch) l (c + 1)
    utf8Length ch
      | ord ch < 0x80 = 1
      | ord ch < 0x800 = 2
      | ord ch < 0x10000 = 3
      | otherwise = 4

rangeJson :: Pos -> Pos -> Json
rangeJson s e = JObject [("start", posJson s), ("end", posJson e)]

posJson :: Pos -> Json
posJson p = JObject [("offset", JNumber (posOffset p)), ("line", JNumber (posLine p)), ("column", JNumber (posColumn p))]

-- | A syntax error, as an object of @range@ (the range recovered from;
-- its end is found in the root given), @label@ (the label, or @null@),
-- @message@ (the message of @%message@, or @null@), @expected@ (as
-- 'expectedJson', in the order of t'Expected') and @rendered@ (the line of
-- 'renderSyntaxError').
syntaxErrorJson :: SyntaxNode -> SyntaxError -> Json
syntaxErrorJson root e =
  JObject
    [ ("range", rangeJson (syntaxErrorPos e) (syntaxPos root (snd (syntaxErrorRange e))))
    , ("label", maybe JNull JString (syntaxErrorLabel e))
    , ("message", maybe JNull JString (syntaxErrorMessage e))
    , ("expected", JArray (map expectedJson (S.toAscList (syntaxErrorExpected e))))
    , ("rendered", JString (renderSyntaxError e))
    ]

-- | What a parser expected, as an object of @kind@ (@\"name\"@,
-- @\"literal\"@, @\"class\"@, @\"any\"@ or @\"end\"@) and @text@ (the name,
-- or the literal or class as written in the grammar; @null@ for the last
-- two).
expectedJson :: Expected -> Json
expectedJson = \case
  ExpectedName t -> pair "name" (JString t)
  ExpectedLiteral t -> pair "literal" (JString t)
  ExpectedClass t -> pair "class" (JString t)
  ExpectedAny -> pair "any" JNull
  ExpectedEnd -> pair "end" JNull
  where
    pair k t = JObject [("kind", JString k), ("text", t)]

-- | The value of a constructor of a type generated for a rule (ADR 0075):
-- an object of @type@ (the name of the type), @constructor@ and @fields@.
constructorJson :: String -> String -> [Json] -> Json
constructorJson ty con fields = JObject [("type", JString (T.pack ty)), ("constructor", JString (T.pack con)), ("fields", JArray fields)]

-- | A value that is not written: @null@.
nullJson :: a -> Json
nullJson _ = JNull

-- | A list, as an array of its elements.
arrayJson :: (a -> Json) -> [a] -> Json
arrayJson f = JArray . map f

-- | 'Nothing' as @null@, and @Just v@ as @v@.
maybeJson :: (a -> Json) -> Maybe a -> Json
maybeJson = maybe JNull
