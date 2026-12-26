{
module Parser (Exp (..), parse) where

import Lexer (Token (..))
}

%name parse
%tokentype { Token }
%error { parseError }

%token
  let { TLet }
  in  { TIn }
  int { TInt $$ }
  var { TVar $$ }
  '=' { TSym '=' }
  '+' { TSym '+' }
  '-' { TSym '-' }
  '*' { TSym '*' }
  '/' { TSym '/' }
  '(' { TSym '(' }
  ')' { TSym ')' }

%right in
%left '+' '-'
%left '*' '/'
%left NEG

%%

Exp :: { Exp }
  : let var '=' Exp in Exp { Let $2 $4 $6 }
  | Exp '+' Exp            { Bin '+' $1 $3 }
  | Exp '-' Exp            { Bin '-' $1 $3 }
  | Exp '*' Exp            { Bin '*' $1 $3 }
  | Exp '/' Exp            { Bin '/' $1 $3 }
  | '-' Exp %prec NEG      { Neg $2 }
  | '(' Exp ')'            { $2 }
  | int                    { Lit $1 }
  | var                    { Var $1 }

{
data Exp = Let String Exp Exp | Bin Char Exp Exp | Neg Exp | Lit Int | Var String
  deriving Show

parseError :: [Token] -> a
parseError ts = error ("parse error before " ++ show (take 1 ts))
}
