{
module Lexer (Token (..), lexer) where
}

%wrapper "basic"

$digit = 0-9
$alpha = [a-zA-Z]

tokens :-
  $white+                       ;
  "--".*                        ;
  let                           { \_ -> TLet }
  in                            { \_ -> TIn }
  $digit+                       { \s -> TInt (read s) }
  $alpha [$alpha $digit \_ \']* { \s -> TVar s }
  [\=\+\-\*\/\(\)]              { \s -> TSym (head s) }

{
data Token = TLet | TIn | TInt Int | TVar String | TSym Char
  deriving (Eq, Show)

lexer :: String -> [Token]
lexer = alexScanTokens
}
