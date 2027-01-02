{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE ExistentialQuantification #-}
-- The exceptions, the types at run time, and the values of the failures of a program
-- (ADR 0190). Every program has this module: the compiler calls the functions at its end.
module GHC.Internal.Exception
  ( Typeable
  , TypeRep
  , typeOf
  , typeRep
  , cast
  , gcast
  , Exception (..)
  , SomeException (..)
  , ErrorCall (..)
  , PatternMatchFail (..)
  , RecSelError (..)
  , RecConError (..)
  , NoMethodError (..)
  , ArithException (..)
  , SomeAsyncException (..)
  , AsyncException (..)
  , asyncExceptionToException
  , asyncExceptionFromException
  , ExitCode (..)
  , IOException (..)
  , IOErrorType (..)
  , IOError
  , userError
  , throw
  , throwIO
  , ioError
  , catch
  , try
  , evaluate
  , MaskingState (..)
  , getMaskingState
  , prim'threadGetMask
  , prim'threadSetMask
  , prim'threadRaisePending
  , prim'threadHoldDelta
  , prim'threadGetExcAsync
  , prim'threadSetExcAsync
  , prim'catch
  , prim'throwIO
  , prim'holdTurn
  , prim'maskWith
  , prim'restoreMask
  , BlockedIndefinitelyOnSTM (..)
  , Prim'Str
  , unpackStr
  ) where

import GHC.Internal.CInt (CInt)
import GHC.Internal.Handle (Handle, handleNumber)

-- Types at run time --------------------------------------------------------------------

-- A constant string of the compiler: the bytes of its UTF-8 encoding.
data Prim'Str

-- The module and the name of a type constructor, or the application of a type.
data TypeRep = Prim'TyCon Prim'Str Prim'Str | Prim'TyApp TypeRep TypeRep

-- The dictionary is the `TypeRep`. The compiler makes the instances.
class Typeable a

prim'typeRep :: Typeable a => proxy a -> TypeRep
prim'typeEq :: TypeRep -> TypeRep -> Bool
-- The name with the modules, in the notation of applications: `Prelude.Maybe (Main.T)`.
prim'typeName :: TypeRep -> Prim'Str
prim'strAppend :: Prim'Str -> Prim'Str -> Prim'Str
prim'strPack :: String -> Prim'Str
prim'packedLen :: Prim'Str -> Int
prim'packedByte :: Prim'Str -> Int -> Int
prim'unsafeCoerce :: a -> b
prim'chr :: Int -> Char

instance Eq TypeRep where
  (==) = prim'typeEq

instance Show TypeRep where
  showsPrec = showTypeRep

showTypeRep :: Int -> TypeRep -> ShowS
showTypeRep d t = case spine t [] of
  (n, []) -> showString n
  ("[]", [a]) -> showString "[" . showTypeRep 0 a . showString "]"
  ("->", [a, b]) -> showParen (d > 8) (showTypeRep 9 a . showString " -> " . showTypeRep 8 b)
  ('(' : commas, a : as)
    | length commas == length as + 1 ->
        showString "(" . showTypeRep 0 a . foldr (\b r -> showString "," . showTypeRep 0 b . r) (showString ")") as
  (n, args) -> showParen (d > 9) (showString n . foldr (\b r -> showString " " . showTypeRep 10 b . r) id args)
  where
    spine (Prim'TyCon _ n) args = (unpackStr n, args)
    spine (Prim'TyApp f a) args = spine f (a : args)

-- A literal string of a library in `prim'strPack` takes less code than as a list.
unpackStr :: Prim'Str -> String
unpackStr s = go 0
  where
    go :: Int -> String
    go i = if i >= prim'packedLen s then "" else decoded i (prim'packedByte s i)
    decoded :: Int -> Int -> String
    decoded i b =
      if b < 128 then prim'chr b : go (i + 1)
      else if b < 224 then more 1 (b - 192) i
      else if b < 240 then more 2 (b - 224) i
      else more 3 (b - 240) i
    -- The `n` bytes after byte `i`, each with six bits of the character.
    more :: Int -> Int -> Int -> String
    more n c i =
      if n == 0 then prim'chr c : go (i + 1)
      else more (n - 1) (c * 64 + prim'packedByte s (i + 1) - 128) (i + 1)

data Prim'Proxy a = Prim'Proxy

typeOf :: Typeable a => a -> TypeRep
typeOf x = prim'typeRep (proxyOf x)
  where
    proxyOf :: a -> Prim'Proxy a
    proxyOf _ = Prim'Proxy

typeRep :: Typeable a => proxy a -> TypeRep
typeRep p = prim'typeRep p

cast :: (Typeable a, Typeable b) => a -> Maybe b
cast = convert Prim'Proxy Prim'Proxy
  where
    convert :: (Typeable a, Typeable b) => Prim'Proxy a -> Prim'Proxy b -> a -> Maybe b
    convert p q x = if prim'typeRep p == prim'typeRep q then Just (prim'unsafeCoerce x) else Nothing

gcast :: (Typeable a, Typeable b) => c a -> Maybe (c b)
gcast = convert Prim'Proxy Prim'Proxy
  where
    convert :: (Typeable a, Typeable b) => Prim'Proxy a -> Prim'Proxy b -> c a -> Maybe (c b)
    convert p q x = if prim'typeRep p == prim'typeRep q then Just (prim'unsafeCoerce x) else Nothing

-- The class ----------------------------------------------------------------------------

data SomeException = forall e. Exception e => SomeException e

class (Typeable e, Show e) => Exception e where
  toException :: e -> SomeException
  fromException :: SomeException -> Maybe e
  displayException :: e -> String
  toException e = SomeException e
  fromException (SomeException e) = cast e
  displayException e = show e

instance Show SomeException where
  showsPrec d (SomeException e) = showsPrec d e

instance Exception SomeException where
  toException e = e
  fromException e = Just e
  displayException (SomeException e) = displayException e

-- The types ----------------------------------------------------------------------------

-- Every program reads this module, and the compiler parses the code of a `deriving` at each
-- run, so the instances are written out.

newtype ErrorCall = ErrorCall String

instance Eq ErrorCall where
  ErrorCall a == ErrorCall b = a == b

instance Ord ErrorCall where
  compare (ErrorCall a) (ErrorCall b) = compare a b

instance Show ErrorCall where
  showsPrec _ (ErrorCall s) = showString s

instance Exception ErrorCall

newtype PatternMatchFail = PatternMatchFail String

instance Show PatternMatchFail where
  showsPrec _ (PatternMatchFail s) = showString s

instance Exception PatternMatchFail

newtype RecSelError = RecSelError String

instance Show RecSelError where
  showsPrec _ (RecSelError s) = showString s

instance Exception RecSelError

newtype RecConError = RecConError String

instance Show RecConError where
  showsPrec _ (RecConError s) = showString s

instance Exception RecConError

newtype NoMethodError = NoMethodError String

instance Show NoMethodError where
  showsPrec _ (NoMethodError s) = showString s

instance Exception NoMethodError

data ArithException
  = Overflow
  | Underflow
  | LossOfPrecision
  | DivideByZero
  | Denormal
  | RatioZeroDenominator

tagArithException :: ArithException -> Int
tagArithException e = case e of
  Overflow -> 0
  Underflow -> 1
  LossOfPrecision -> 2
  DivideByZero -> 3
  Denormal -> 4
  _ -> 5

instance Eq ArithException where
  a == b = tagArithException a == tagArithException b

instance Ord ArithException where
  compare a b = compare (tagArithException a) (tagArithException b)

instance Show ArithException where
  showsPrec _ e = showString (case e of
    Overflow -> "arithmetic overflow"
    Underflow -> "arithmetic underflow"
    LossOfPrecision -> "loss of precision"
    DivideByZero -> "divide by zero"
    Denormal -> "denormal"
    RatioZeroDenominator -> "Ratio has zero denominator")

instance Exception ArithException

data SomeAsyncException = forall e. Exception e => SomeAsyncException e

instance Show SomeAsyncException where
  showsPrec d (SomeAsyncException e) = showsPrec d e

instance Exception SomeAsyncException where
  displayException (SomeAsyncException e) = displayException e

asyncExceptionToException :: Exception e => e -> SomeException
asyncExceptionToException e = toException (SomeAsyncException e)

asyncExceptionFromException :: Exception e => SomeException -> Maybe e
asyncExceptionFromException se = case fromException se of
  Just (SomeAsyncException e) -> cast e
  Nothing -> Nothing

data AsyncException = StackOverflow | HeapOverflow | ThreadKilled | UserInterrupt

tagAsyncException :: AsyncException -> Int
tagAsyncException e = case e of
  StackOverflow -> 0
  HeapOverflow -> 1
  ThreadKilled -> 2
  _ -> 3

instance Eq AsyncException where
  a == b = tagAsyncException a == tagAsyncException b

instance Ord AsyncException where
  compare a b = compare (tagAsyncException a) (tagAsyncException b)

instance Show AsyncException where
  showsPrec _ e = showString (case e of
    StackOverflow -> "stack overflow"
    HeapOverflow -> "heap overflow"
    ThreadKilled -> "thread killed"
    UserInterrupt -> "user interrupt")

instance Exception AsyncException where
  toException = asyncExceptionToException
  fromException = asyncExceptionFromException

data ExitCode = ExitSuccess | ExitFailure Int

instance Eq ExitCode where
  ExitSuccess == ExitSuccess = True
  ExitFailure a == ExitFailure b = a == b
  _ == _ = False

instance Ord ExitCode where
  compare ExitSuccess ExitSuccess = EQ
  compare ExitSuccess _ = LT
  compare _ ExitSuccess = GT
  compare (ExitFailure a) (ExitFailure b) = compare a b

instance Show ExitCode where
  showsPrec _ ExitSuccess = showString "ExitSuccess"
  showsPrec d (ExitFailure n) = showParen (d > 10) (showString "ExitFailure " . showsPrec 11 n)

instance Exception ExitCode

data IOErrorType
  = AlreadyExistsError
  | DoesNotExistError
  | AlreadyInUseError
  | FullError
  | EOFError
  | IllegalOperation
  | InappropriateType
  | InvalidArgument
  | PermissionError
  | ResourceVanished
  | UnsupportedOperation
  | UserError
  | OtherError
  | UnsatisfiedConstraints

tagIOErrorType :: IOErrorType -> Int
tagIOErrorType e = case e of
  AlreadyExistsError -> 0
  DoesNotExistError -> 1
  AlreadyInUseError -> 2
  FullError -> 3
  EOFError -> 4
  IllegalOperation -> 5
  InappropriateType -> 6
  InvalidArgument -> 7
  PermissionError -> 8
  ResourceVanished -> 9
  UnsupportedOperation -> 10
  UserError -> 11
  OtherError -> 12
  _ -> 13

instance Eq IOErrorType where
  a == b = tagIOErrorType a == tagIOErrorType b

instance Ord IOErrorType where
  compare a b = compare (tagIOErrorType a) (tagIOErrorType b)

instance Show IOErrorType where
  showsPrec _ t = showString (unpackStr (case t of
    AlreadyExistsError -> prim'strPack "already exists"
    DoesNotExistError -> prim'strPack "does not exist"
    AlreadyInUseError -> prim'strPack "resource busy"
    FullError -> prim'strPack "resource exhausted"
    EOFError -> prim'strPack "end of file"
    IllegalOperation -> prim'strPack "illegal operation"
    InappropriateType -> prim'strPack "inappropriate type"
    InvalidArgument -> prim'strPack "invalid argument"
    PermissionError -> prim'strPack "permission denied"
    ResourceVanished -> prim'strPack "resource vanished"
    UnsupportedOperation -> prim'strPack "unsupported operation"
    UserError -> prim'strPack "user error"
    OtherError -> prim'strPack "failed"
    UnsatisfiedConstraints -> prim'strPack "unsatisfied constraints"))

-- Matches GHC 9.10.3's IOException record layout.
data IOException = IOError
  { ioe_handle :: Maybe Handle
  , ioe_type :: IOErrorType
  , ioe_location :: String
  , ioe_description :: String
  , ioe_errno :: Maybe CInt
  , ioe_filename :: Maybe FilePath
  }

instance Eq IOException where
  IOError h t loc desc errno file == IOError h' t' loc' desc' errno' file' =
    h == h' && t == t' && loc == loc' && desc == desc' && errno == errno' && file == file'

type IOError = IOException

instance Show IOException where
  showsPrec _ (IOError h t loc desc _ file) =
    (case (file, h) of
      (Just f, _) -> showString f . showString ": "
      (Nothing, Just n) -> shows n . showString ": "
      (Nothing, Nothing) -> id)
      . (if null loc then id else showString loc . showString ": ")
      . shows t
      . (if null desc then id else showString " (" . showString desc . showString ")")

instance Exception IOException

userError :: String -> IOError
userError s = IOError Nothing UserError "" s Nothing Nothing

-- Functions ----------------------------------------------------------------------------

prim'throw :: SomeException -> a
prim'throwIO :: SomeException -> IO a
prim'catch :: IO a -> (SomeException -> IO a) -> IO a
prim'hPutBytes :: Int -> Prim'Str -> Int -> IO Int
prim'threadGetMask :: IO Int
prim'threadSetMask :: Int -> IO Int
prim'threadRaisePending :: Int -> IO Int
prim'threadHoldDelta :: Int -> IO Int
prim'threadGetExcAsync :: IO Int
prim'threadSetExcAsync :: Int -> IO Int

data BlockedIndefinitelyOnSTM = BlockedIndefinitelyOnSTM

instance Show BlockedIndefinitelyOnSTM where
  showsPrec _ _ = showString "thread blocked indefinitely in an STM transaction"

instance Exception BlockedIndefinitelyOnSTM

data MaskingState
  = Unmasked
  | MaskedInterruptible
  | MaskedUninterruptible

tagMaskingState :: MaskingState -> Int
tagMaskingState m = case m of
  Unmasked -> 0
  MaskedInterruptible -> 1
  MaskedUninterruptible -> 2

instance Eq MaskingState where
  a == b = tagMaskingState a == tagMaskingState b

instance Ord MaskingState where
  compare a b = compare (tagMaskingState a) (tagMaskingState b)

instance Show MaskingState where
  showsPrec _ m = showString (case m of
    Unmasked -> "Unmasked"
    MaskedInterruptible -> "MaskedInterruptible"
    MaskedUninterruptible -> "MaskedUninterruptible")

getMaskingState :: IO MaskingState
getMaskingState = do
  m <- prim'threadGetMask
  return (if m == 0 then Unmasked else if m == 1 then MaskedInterruptible else MaskedUninterruptible)

prim'holdTurn :: IO a -> IO a
prim'holdTurn !io = do
  _ <- prim'threadHoldDelta 1
  r <- prim'catch io (\se -> prim'threadHoldDelta (0 - 1) >> prim'throwIO se)
  _ <- prim'threadHoldDelta (0 - 1)
  return r

-- A program where another thread can throw an exception to this one has `f'masked` in the place of
-- `f`, for each `f` of the library with such a partner (ADR 0250). Inside `f'masked`, `f` is the
-- function without a mask. The compiler makes this change, so a program without threads stays as
-- it is. Both take the same number of arguments to the left of `=`.

-- Runs `io` with at least `level` as the state of the mask. Gives `io` the state from before. An
-- exception leaves the state as it is, and `catch` sets it back. Or another one could come before
-- the handler.
prim'maskWith :: Int -> (Int -> IO a) -> IO a
prim'maskWith level io = do
  prev <- prim'threadGetMask
  _ <- prim'threadSetMask (if prev > level then prev else level)
  r <- io prev
  _ <- prim'threadSetMask prev
  if prev == 0 then prim'threadRaisePending 0 >> return r else return r

-- Runs `io` with the state `prev` that `prim'maskWith` gave.
prim'restoreMask :: Int -> IO a -> IO a
prim'restoreMask prev io = do
  cur <- prim'threadGetMask
  _ <- prim'threadSetMask prev
  if prev == 0 then prim'threadRaisePending 0 >> return () else return ()
  r <- prim'catch io (\se -> prim'threadSetMask cur >> prim'throwIO se)
  _ <- prim'threadSetMask cur
  return r

throw :: Exception e => e -> a
throw e = prim'throw (toException e)

throwIO :: Exception e => e -> IO a
throwIO e = prim'throwIO (toException e)

ioError :: IOError -> IO a
ioError = throwIO

catch :: Exception e => IO a -> (e -> IO a) -> IO a
catch m h = do
  prev <- prim'threadGetMask
  prim'catch m (\se -> case fromException se of
    Just e -> do
      _ <- prim'threadSetExcAsync 0
      let hmask = if prev < 1 then 1 else prev
      _ <- prim'threadSetMask hmask
      r <- prim'catch (h e) (\se2 -> prim'threadSetMask prev >> prim'throwIO se2)
      _ <- prim'threadSetMask prev
      if prev == 0 then prim'threadRaisePending 0 >> return r else return r
    Nothing -> prim'throwIO se)

try :: Exception e => IO a -> IO (Either e a)
try m = catch (m >>= \a -> return (Right a)) (\e -> return (Left e))

evaluate :: a -> IO a
evaluate x = return () >>= \_ -> prim'seq x (return x)

prim'seq :: a -> b -> b

-- For the compiler ---------------------------------------------------------------------

-- The values that the failures of a program throw. The compiler knows the messages of the
-- second group.
errorCallFailure, userErrorFailure :: String -> SomeException
errorCallFailure s = SomeException (ErrorCall s)
userErrorFailure s = SomeException (userError s)

patternMatchFailure, recSelFailure, recConFailure, noMethodFailure :: Prim'Str -> SomeException
patternMatchFailure s = SomeException (PatternMatchFail (unpackStr s))
recSelFailure s = SomeException (RecSelError (unpackStr s))
recConFailure s = SomeException (RecConError (unpackStr s))
noMethodFailure s = SomeException (NoMethodError (unpackStr s))

divideByZeroFailure, overflowFailure, underflowFailure, ratioZeroDenominatorFailure :: SomeException
divideByZeroFailure = SomeException DivideByZero
overflowFailure = SomeException Overflow
underflowFailure = SomeException Underflow
ratioZeroDenominatorFailure = SomeException RatioZeroDenominator

-- The exit code of a program that ends with the exception. It writes the message of an
-- exception other than an exit code to the standard error. A reader of the standard output
-- that ended first is no failure (ADR 0196). Every executable has this function, so it uses
-- little of the library: a match without a last alternative for all values would keep the
-- exception of a failed match.
uncaughtException :: SomeException -> IO Int
uncaughtException (SomeException e) = case cast e of
  Just code -> return (case code of
    ExitFailure n -> if n < 1 then 255 else if n > 255 then 255 else n
    _ -> 0)
  _ -> if outputVanished (cast e) then return 0 else do
    message <- prim'catch (evaluate (prim'strPack (first 65536 (displayException e))))
      (\_ -> return (prim'strPack "(exception while showing the message)"))
    let line = prim'strAppend (prim'strPack "mimoid: uncaught exception ")
          (prim'strAppend (prim'typeName (typeOf e)) (prim'strAppend (prim'strPack ": ") (ended message)))
    _ <- prim'hPutBytes 2 line (prim'packedLen line)
    return 1
  where
    outputVanished :: Maybe IOException -> Bool
    outputVanished r = case r of
      Just (IOError (Just h) ResourceVanished _ _ _ _) -> handleNumber h == 1
      _ -> False
    first :: Int -> String -> String
    first n s = if n == 0 then "" else case s of
      c : r -> c : first (n - 1) r
      _ -> ""
    ended m = case prim'packedLen m of
      0 -> prim'strPack "\n"
      n -> if prim'packedByte m (n - 1) == 10 then m else prim'strAppend m (prim'strPack "\n")
