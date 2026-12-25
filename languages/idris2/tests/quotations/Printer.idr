module Printer

import Language.Reflection.TT
import Language.Reflection.TTImp

export
pos : (Int, Int) -> String
pos (l, c) = show l ++ "." ++ show c

export
sfc : FC -> String
sfc (MkFC (PhysicalIdrSrc (MkMI (m :: _))) a b) = m ++ "@" ++ pos a ++ "-" ++ pos b
sfc (MkFC _ a b) = "?@" ++ pos a ++ "-" ++ pos b
sfc (MkVirtualFC _ a b) = "v@" ++ pos a ++ "-" ++ pos b
sfc EmptyFC = "-"

export
strs : List String -> String
strs [] = ""
strs (x :: []) = x
strs (x :: xs) = x ++ "," ++ strs xs

export
snm : Name -> String
snm (NS (MkNS ns) n) = "NS[" ++ strs ns ++ "]" ++ snm n
snm (UN (Basic s)) = s
snm (UN (Field s)) = "." ++ s
snm (UN Underscore) = "_"
snm (MN s i) = "{" ++ s ++ ":" ++ show i ++ "}"
snm (DN s n) = "DN"
snm (Nested _ n) = "Nested"
snm _ = "block"

export
sct : Count -> String
sct M0 = "0"
sct M1 = "1"
sct MW = "w"

export
sprim : PrimType -> String
sprim IntType = "Int"
sprim IntegerType = "Integer"
sprim StringType = "String"
sprim CharType = "Char"
sprim DoubleType = "Double"
sprim Bits8Type = "Bits8"
sprim _ = "prim"

export
scon : Constant -> String
scon (I n) = "I " ++ show n
scon (BI n) = "BI " ++ show n
scon (Str s) = "Str " ++ show s
scon (Ch c) = "Ch " ++ show c
scon (Db d) = "Db " ++ show d
scon (PrT t) = "PrT " ++ sprim t
scon _ = "con"

mutual
  export
  par : List TTImp -> String
  par [] = ""
  par (x :: xs) = " " ++ st x ++ par xs

  export
  at : FC -> String
  at fc = "<" ++ sfc fc ++ ">"

  export
  spi : PiInfo TTImp -> String
  spi ImplicitArg = "{}"
  spi ExplicitArg = "()"
  spi AutoImplicit = "auto"
  spi (DefImplicit t) = "def" ++ st t

  export
  smn : Maybe Name -> String
  smn Nothing = "_"
  smn (Just n) = snm n

  export
  node : String -> FC -> String -> List TTImp -> String
  node name fc more ts = "(" ++ name ++ at fc ++ more ++ par ts ++ ")"

  export
  st : TTImp -> String
  st (IVar fc n) = "`" ++ snm n ++ at fc
  st (IPi fc c p n a r) = node "Pi" fc (" " ++ sct c ++ spi p ++ smn n) [a, r]
  st (ILam fc c p n a r) = node "Lam" fc (" " ++ sct c ++ spi p ++ smn n) [a, r]
  st (ILet fc lfc c n t v s) = node "Let" fc (at lfc ++ " " ++ sct c ++ snm n) [t, v, s]
  st (ICase fc _ v t cs) = node "Case" fc "" [v, t] ++ scs cs
  st (ILocal fc ds t) = node "Local" fc (sds ds) [t]
  st (IUpdate fc us t) = node "Update" fc (sup us) [t]
  st (IApp fc a b) = node "App" fc "" [a, b]
  st (INamedApp fc a n b) = node "Named" fc (" " ++ snm n) [a, b]
  st (IAutoApp fc a b) = node "Auto" fc "" [a, b]
  st (IWithApp fc a b) = node "With" fc "" [a, b]
  st (ISearch fc d) = node "Search" fc (" " ++ show d) []
  st (IAlternative fc FirstSuccess ts) = node "First" fc "" ts
  st (IAlternative fc Unique ts) = node "Unique" fc "" ts
  st (IAlternative fc (UniqueDefault d) ts) = node "Default" fc "" (d :: ts)
  st (IRewrite fc a b) = node "Rewrite" fc "" [a, b]
  st (IBindHere fc _ t) = node "BindHere" fc "" [t]
  st (IBindVar fc n) = node "BindVar" fc (" " ++ snm n) []
  st (IAs fc nfc _ n t) = node "As" fc (at nfc ++ " " ++ snm n) [t]
  st (IMustUnify fc _ t) = node "Dot" fc "" [t]
  st (IDelayed fc LLazy t) = node "Lazy" fc "" [t]
  st (IDelayed fc LInf t) = node "Inf" fc "" [t]
  st (IDelayed fc LUnknown t) = node "Delayed" fc "" [t]
  st (IDelay fc t) = node "Delay" fc "" [t]
  st (IForce fc t) = node "Force" fc "" [t]
  st (IQuote fc t) = node "Quote" fc "" [t]
  st (IQuoteName fc n) = node "QuoteName" fc (snm n) []
  st (IQuoteDecl fc ds) = node "QuoteDecl" fc (sds ds) []
  st (IUnquote fc t) = node "Unquote" fc "" [t]
  st (IPrimVal fc c) = node "Prim" fc (" " ++ scon c) []
  st (IType fc) = node "Type" fc "" []
  st (IHole fc s) = node "Hole" fc s []
  st (Implicit fc b) = node "Implicit" fc (if b then " T" else " F") []
  st (IWithUnambigNames fc _ t) = node "Unambig" fc "" [t]

  export
  sup : List IFieldUpdate -> String
  sup [] = ""
  sup (ISetField p t :: us) = " " ++ strs p ++ ":=" ++ st t ++ sup us
  sup (ISetFieldApp p t :: us) = " " ++ strs p ++ "$=" ++ st t ++ sup us

  export
  scs : List Clause -> String
  scs [] = "."
  scs (PatClause fc l r :: cs) = "\n  |" ++ at fc ++ par [l, r] ++ scs cs
  scs (ImpossibleClause fc l :: cs) = "\n  |!" ++ at fc ++ par [l] ++ scs cs
  scs (WithClause fc l _ _ _ _ _ :: cs) = "\n  |w" ++ at fc ++ par [l] ++ scs cs

  export
  sds : List Decl -> String
  sds [] = "."
  sds (d :: ds) = "\n " ++ sd d ++ sds ds

  export
  sd : Decl -> String
  sd (IClaim (MkFCVal fc (MkIClaimData c v o (MkTy tfc (MkFCVal nfc n) t)))) = "Claim" ++ at fc ++ at tfc ++ at nfc ++ " " ++ sct c ++ svis v ++ sopts o ++ snm n ++ " " ++ st t
  sd (IDef fc n cs) = "Def" ++ at fc ++ " " ++ snm n ++ scs cs
  sd (IData fc v o (MkData dfc n t _ cs)) = "Data" ++ at fc ++ at dfc ++ (case v of { DefaultedValue => "-"; SpecifiedValue v => svis v }) ++ sdt o ++ snm n ++ (case t of { Nothing => "~"; Just t => st t }) ++ sty cs
  sd _ = "decl"

  export
  stot : TotalReq -> String
  stot Total = "total "
  stot CoveringOnly = "covering "
  stot PartialOK = "partial "

  export
  sdt : Maybe TotalReq -> String
  sdt Nothing = ""
  sdt (Just t) = stot t

  export
  sopts : List FnOpt -> String
  sopts [] = ""
  sopts (Inline :: os) = "inline " ++ sopts os
  sopts (NoInline :: os) = "noinline " ++ sopts os
  sopts (TCInline :: os) = "tcinline " ++ sopts os
  sopts (Hint True :: os) = "hint " ++ sopts os
  sopts (Macro :: os) = "macro " ++ sopts os
  sopts (Totality t :: os) = stot t ++ sopts os
  sopts (_ :: os) = "option " ++ sopts os

  export
  svis : Visibility -> String
  svis Private = "private "
  svis Export = "export "
  svis Public = "public "

  export
  sty : List ITy -> String
  sty [] = "."
  sty (MkTy tfc (MkFCVal nfc n) t :: ts) = "\n  :" ++ at tfc ++ at nfc ++ snm n ++ " " ++ st t ++ sty ts
