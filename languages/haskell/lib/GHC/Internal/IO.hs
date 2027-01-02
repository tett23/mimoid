{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE UnboxedTuples #-}
-- Input and output with handles (ADR 0196). Every program has this module: the Prelude shows
-- its functions, and `System.IO` exports the others.
module GHC.Internal.IO
  ( Prim'Bytes
  , IOMode (..)
  , BufferMode (..)
  , putStr
  , putStrLn
  , print
  , hPutStr
  , hPutStrLn
  , readFile
  , readFileLazy
  , writeFile
  , appendFile
  , openFile
  , openBinaryFile
  , withFile
  , withBinaryFile
  , hClose
  , hFlush
  , hSetBuffering
  , hSetEncoding
  , hSetBinaryMode
  , hWaitForInput
  , hGetContents'
  , putChar
  , getChar
  , getLine
  , getContents
  , interact
  , hGetChar
  , hGetLine
  , hGetContents
  , ensureNotLazy
  , readBytes
  , hGetBytes
  , hPutBytes
  , encodePath
  , decodePath
  ) where

import GHC.IO.Encoding (TextEncoding (..), char8, utf8)
import GHC.Internal.Exception
import GHC.Internal.Handle
import GHC.Internal.IOError (handleError, ioErrFromCode)

-- A byte string, as in `Data.ByteString`.
data Prim'Bytes

-- A mutable reference, as in `Data.IORef`.
data Prim'Ref a

-- The compiler parses the code of a `deriving` at each run, so the instances of this module are
-- written out, as in `GHC.Internal.Exception`. They do what the derived ones do.

data IOMode = ReadMode | WriteMode | AppendMode | ReadWriteMode

instance Eq IOMode where
  a == b = fromEnum a == fromEnum b

instance Ord IOMode where
  compare a b = compare (fromEnum a) (fromEnum b)

instance Enum IOMode where
  fromEnum ReadMode = 0
  fromEnum WriteMode = 1
  fromEnum AppendMode = 2
  fromEnum ReadWriteMode = 3
  toEnum 0 = ReadMode
  toEnum 1 = WriteMode
  toEnum 2 = AppendMode
  toEnum 3 = ReadWriteMode
  toEnum n =
    error ("toEnum{IOMode}: tag (" ++ show n ++ ") is outside of enumeration's range (0,3)")
  enumFrom x = enumFromTo x ReadWriteMode
  enumFromThen x y =
    enumFromThenTo x y (if fromEnum y >= fromEnum x then ReadWriteMode else ReadMode)
  succ ReadWriteMode = error "succ{IOMode}: tried to take `succ' of last tag in enumeration"
  succ x = toEnum (fromEnum x + 1)
  pred ReadMode = error "pred{IOMode}: tried to take `pred' of first tag in enumeration"
  pred x = toEnum (fromEnum x - 1)

instance Show IOMode where
  showsPrec _ ReadMode = showString "ReadMode"
  showsPrec _ WriteMode = showString "WriteMode"
  showsPrec _ AppendMode = showString "AppendMode"
  showsPrec _ ReadWriteMode = showString "ReadWriteMode"

data BufferMode = NoBuffering | LineBuffering | BlockBuffering (Maybe Int)

instance Eq BufferMode where
  NoBuffering == NoBuffering = True
  LineBuffering == LineBuffering = True
  BlockBuffering a == BlockBuffering b = a == b
  _ == _ = False

instance Ord BufferMode where
  compare (BlockBuffering a) (BlockBuffering b) = compare a b
  compare a b = compare (number a) (number b)
    where
      number :: BufferMode -> Int
      number NoBuffering = 0
      number LineBuffering = 1
      number (BlockBuffering _) = 2

instance Show BufferMode where
  showsPrec _ NoBuffering = showString "NoBuffering"
  showsPrec _ LineBuffering = showString "LineBuffering"
  showsPrec d (BlockBuffering size) =
    showParen (d >= 11) (showString "BlockBuffering " . showsPrec 11 size)

prim'strPack :: String -> Prim'Str
prim'bytesNew :: Int -> IO Prim'Bytes
prim'bytesSet :: Prim'Bytes -> Int -> Int -> IO ()
-- Writes a character in an encoding and returns the number of its bytes, or 0 if the encoding
-- does not have it.
prim'bytesPutChar :: Prim'Bytes -> Int -> Int -> Int -> IO Int
prim'bytesCopy :: Prim'Bytes -> Int -> Prim'Bytes -> Int -> Int -> IO ()
prim'bytesGet :: Prim'Bytes -> Int -> Int
prim'bytesLen :: Prim'Bytes -> Int
prim'runIO :: IO a -> a
prim'newIORef :: a -> IO (Prim'Ref a)
prim'readIORef :: Prim'Ref a -> IO a
prim'writeIORef :: Prim'Ref a -> a -> IO ()
prim'seq :: a -> b -> b
prim'ord :: Char -> Int
prim'chr :: Int -> Char
prim'andInt :: Int -> Int -> Int
prim'shiftRInt :: Int -> Int -> Int

prim'fileSize :: Prim'Bytes -> IO Int
prim'readFileInto :: Prim'Bytes -> Prim'Bytes -> Int -> IO Int
prim'hGetSomeInto :: Int -> Prim'Bytes -> Int -> IO Int
prim'hPutBytes :: Int -> Prim'Bytes -> Int -> IO Int
prim'hOpen :: Prim'Bytes -> Int -> IO Int
prim'hClose :: Int -> IO Int
prim'hCheck :: Int -> Int -> IO Int
prim'hWait :: Int -> Int -> IO Int
prim'handleEncoding :: Int -> IO Int
prim'handleSetEncoding :: Int -> Int -> IO Int

-- Throws the exception of a negative result of the host.
check :: String -> Handle -> Int -> IO ()
check loc h rc = if rc < 0 then throwIO (handleError loc h rc) else return ()

-- Characters to bytes --------------------------------------------------------------------

-- The number of bytes, the characters that follow, and whether the encoding does not have the
-- first of these.
data Encoded = Encoded Int String Bool

-- The loops below are functions that call themselves directly, not chains of actions: a chain,
-- and an argument that waits for its value, use the stack in WebAssembly. An action in such a
-- loop runs when its result is needed. An argument that a call computes is strict, and `if` stands
-- for guards, because a program can write one character at a time and every program has this code.

-- `n` and the number of characters of `s`, at most `most`.
countTo :: Int -> Int -> String -> Int
countTo most !n s = if n == most then n else case s of
  _ : rest -> countTo most (n + 1) rest
  _ -> n

-- Writes at most `count` characters of `s` at `pos` of a buffer with 4 bytes for each.
encode :: Int -> Prim'Bytes -> Int -> Int -> String -> Encoded
encode enc buf !pos !count s = if count == 0 then Encoded pos s False else case s of
  c : rest -> case prim'runIO (prim'bytesPutChar buf pos enc (prim'ord c)) of
    0 -> Encoded pos s True
    width -> encode enc buf (pos + width) (count - 1) rest
  _ -> Encoded pos s False

invalid :: String -> Maybe Handle -> Maybe FilePath -> String -> IOException
invalid loc h file what = IOError h InvalidArgument loc what Nothing file

-- The function that a program called. A name as a string would be built for every call.
data Writer = PutStr | PutStrLn | HPutStr | HPutStrLn | WriteFile | AppendFile

writerName :: Writer -> String
writerName w = unpackStr (case w of
  PutStr -> prim'strPack "putStr"
  PutStrLn -> prim'strPack "putStrLn"
  HPutStr -> prim'strPack "hPutStr"
  HPutStrLn -> prim'strPack "hPutStrLn"
  WriteFile -> prim'strPack "writeFile"
  AppendFile -> prim'strPack "appendFile")

-- Writes parts of 2047 characters. A part with an exception is not written. The action is one
-- function, not a chain, because a program can write one character at a time.
writeText :: Writer -> Handle -> String -> IO ()
writeText w h s = IO (\world -> case handleNumber h of
  !n -> case prim'runIO (prim'handleEncoding n) of
    !enc -> if enc < 0
      then writeFailed w h enc
      else case writeParts w h n enc s of
        () -> (# world, () #))

writeParts :: Writer -> Handle -> Int -> Int -> String -> ()
writeParts w h n enc text = case countTo 2047 0 text of
  !count -> case prim'runIO (prim'bytesNew (4 * count)) of
    !buf -> case encode enc buf 0 count text of
      Encoded len rest bad -> case prim'runIO (prim'hPutBytes n buf len) of
        !rc -> if rc < 0
          then writeFailed w h rc
          else if bad
            then writeFailed w h 0
            else case rest of
              [] -> ()
              _ -> writeParts w h n enc rest

-- Throws the failure `rc`, or that of a character without an encoding for 0.
{-# NOINLINE writeFailed #-}
writeFailed :: Writer -> Handle -> Int -> a
writeFailed w h rc = case writerName w of
  !name -> case handleName h of
    !file -> case (if rc < 0
      then handleError name h rc
      else invalid name (Just h) (Just file) (unpackStr (prim'strPack "cannot encode character"))) of
        !e -> throw e

-- A path, an argument or the name of a variable as the bytes of the system.
encodePath :: String -> IO Prim'Bytes
encodePath s = do
  let count = countTo (-1) 0 s
  buf <- prim'bytesNew (4 * count)
  case encode 1 buf 0 count s of
    Encoded len _ bad ->
      if bad
        then throwIO (invalid "encodePath" Nothing (Just s) "cannot encode character")
        else exact buf len

-- A buffer of `cap` bytes that starts with the first `len` bytes of another.
grown :: Prim'Bytes -> Int -> Int -> Prim'Bytes
grown !buf !len !cap = prim'runIO (prim'bytesNew cap >>= \more -> prim'bytesCopy more 0 buf 0 len >> return more)

-- Bytes to characters --------------------------------------------------------------------

-- The length of the character at `i` in UTF-8, or 0 if the bytes are not one.
charLen :: Prim'Bytes -> Int -> Int -> Int
charLen b len i
  | b0 < 0x80 = 1
  | b0 < 0xC2 = 0
  | b0 < 0xE0 = if within 1 0x80 0xBF then 2 else 0
  | b0 < 0xF0 =
      if within 1 (if b0 == 0xE0 then 0xA0 else 0x80) (if b0 == 0xED then 0x9F else 0xBF) && within 2 0x80 0xBF
        then 3
        else 0
  | b0 < 0xF5 =
      if within 1 (if b0 == 0xF0 then 0x90 else 0x80) (if b0 == 0xF4 then 0x8F else 0xBF)
          && within 2 0x80 0xBF
          && within 3 0x80 0xBF
        then 4
        else 0
  | otherwise = 0
  where
    b0 = prim'bytesGet b i
    within k lo hi = i + k < len && (let x = prim'bytesGet b (i + k) in x >= lo && x <= hi)

-- The place of the first byte that is not UTF-8, or -1.
firstInvalid :: Prim'Bytes -> Int -> Int -> Int
firstInvalid b len i
  | i >= len = -1
  | otherwise = case charLen b len i of
      0 -> i
      w -> firstInvalid b len (i + w)

decode :: Int -> Prim'Bytes -> Int -> String
decode enc b len = go 0
  where
    go i
      | i >= len = []
      | enc == 2 = prim'chr (at i) : go (i + 1)
      | otherwise = case charLen b len i of
          0 -> prim'chr (0xDC00 + at i) : go (i + 1)
          width -> charOf b i width : go (i + width)
    at i = prim'bytesGet b i

-- The character at `i`, which `charLen` gave the length of.
charOf :: Prim'Bytes -> Int -> Int -> Char
charOf b i width = prim'chr (case width of
  1 -> at 0
  2 -> (at 0 - 192) * 64 + rest 1
  3 -> ((at 0 - 224) * 64 + rest 1) * 64 + rest 2
  _ -> (((at 0 - 240) * 64 + rest 1) * 64 + rest 2) * 64 + rest 3)
  where
    at k = prim'bytesGet b (i + k)
    rest k = at k - 128

-- Whether the bytes from `i` to `len` start a character that ends after them.
cutChar :: Prim'Bytes -> Int -> Int -> Bool
cutChar b len i
  | b0 < 0xC2 || b0 >= 0xF5 = False
  | have == 1 = True
  | b0 < 0xE0 = False
  | not (b1 >= lowest && b1 <= highest) = False
  | have == 2 = True
  | otherwise = have == 3 && b0 >= 0xF0 && b2 >= 0x80 && b2 <= 0xBF
  where
    have = len - i
    b0 = prim'bytesGet b i
    b1 = prim'bytesGet b (i + 1)
    b2 = prim'bytesGet b (i + 2)
    lowest = if b0 == 0xE0 then 0xA0 else if b0 == 0xF0 then 0x90 else 0x80
    highest = if b0 == 0xED then 0x9F else if b0 == 0xF4 then 0x8F else 0xBF

undecodable :: String -> Maybe Handle -> Maybe FilePath -> Int -> IOException
undecodable loc h file byte =
  invalid loc h file ("cannot decode byte sequence starting from " ++ show byte)

-- The first `len` bytes in the encoding `enc`.
decodeOrThrow :: String -> Maybe Handle -> Maybe FilePath -> Int -> Prim'Bytes -> IO String
decodeOrThrow loc h file enc b =
  let len = prim'bytesLen b
      bad = if enc == 0 then firstInvalid b len 0 else -1
   in if bad >= 0
        then throwIO (undecodable loc h file (prim'bytesGet b bad))
        else return (decode enc b len)

-- An argument or a variable of the system: `len` bytes of `b`.
decodePath :: Prim'Bytes -> Int -> String
decodePath = decode 1

-- Files ----------------------------------------------------------------------------------

modeNumber :: IOMode -> Int
modeNumber m = case m of
  ReadMode -> 0
  WriteMode -> 1
  AppendMode -> 2
  ReadWriteMode -> 3

open :: String -> FilePath -> IOMode -> IO Handle
open loc path mode = do
  bytes <- encodePath path
  n <- prim'hOpen bytes (modeNumber mode)
  if n < 0 then throwIO (ioErrFromCode loc (Just path) n) else return (Prim'Handle n path)

openFile :: FilePath -> IOMode -> IO Handle
openFile = open "openFile"

openBinaryFile :: FilePath -> IOMode -> IO Handle
openBinaryFile path mode = do
  h <- open "openBinaryFile" path mode
  hSetBinaryMode h True
  return h

-- `bracket` of `Control.Exception`, which needs this module.
closing :: Handle -> (Handle -> IO r) -> IO r
closing h act = do
  r <- act h `catch` \e -> hClose h >> throwIO (e :: SomeException)
  hClose h
  return r

withFile :: FilePath -> IOMode -> (Handle -> IO r) -> IO r
withFile path mode act = open "withFile" path mode >>= \h -> closing h act

withBinaryFile :: FilePath -> IOMode -> (Handle -> IO r) -> IO r
withBinaryFile path mode act =
  open "withBinaryFile" path mode >>= \h -> closing h (\h' -> hSetBinaryMode h' True >> act h')

withFile'masked, withBinaryFile'masked :: FilePath -> IOMode -> (Handle -> IO r) -> IO r
withFile'masked path mode act =
  prim'maskWith 1 (\prev -> withFile path mode (\h -> prim'restoreMask prev (act h)))
withBinaryFile'masked path mode act =
  prim'maskWith 1 (\prev -> withBinaryFile path mode (\h -> prim'restoreMask prev (act h)))

hClose :: Handle -> IO ()
hClose h = do
  let !n = handleNumber h
  _ <- updateLazyHandles (\handles -> Just (without n handles))
  prim'hClose n >>= check "hClose" h

-- The numbers of the open handles that `hGetContents` reads. GHC calls these semi-closed. The list
-- is evaluated to its end before it is written.
{-# NOINLINE lazyHandles #-}
lazyHandles :: Prim'Ref [Int]
lazyHandles = prim'runIO (prim'newIORef [])

-- Writes the new list, if there is one, and returns whether there is. No other thread comes between
-- the read and the write (ADR 0250).
updateLazyHandles :: ([Int] -> Maybe [Int]) -> IO Bool
updateLazyHandles f = prim'seq lazyHandles (prim'holdTurn (IO (\world ->
  case prim'runIO (prim'readIORef lazyHandles) of
    !before -> case f before of
      Just !after -> case prim'runIO (prim'writeIORef lazyHandles after) of () -> (# world, True #)
      _ -> (# world, False #))))

without :: Int -> [Int] -> [Int]
without n ns = case ns of
  [] -> []
  m : rest -> if m == n then rest else case without n rest of !others -> m : others

-- Fails for a handle that `hGetContents` reads.
ensureNotLazy :: String -> Handle -> IO ()
ensureNotLazy loc h = do
  handles <- prim'readIORef lazyHandles
  if handleNumber h `elem` handles then throwIO (semiClosed loc h) else return ()

semiClosed :: String -> Handle -> IOException
semiClosed loc h = IOError (Just h) IllegalOperation loc "handle is semi-closed" Nothing (Just (handleName h))

-- Nothing waits in a buffer: a write ends before the function returns.
hFlush :: Handle -> IO ()
hFlush h = prim'hCheck (handleNumber h) 1 >>= check "hFlush" h

hSetBuffering :: Handle -> BufferMode -> IO ()
hSetBuffering h _ = prim'hCheck (handleNumber h) 2 >>= check "hSetBuffering" h

hSetEncoding :: Handle -> TextEncoding -> IO ()
hSetEncoding h (Prim'TextEncoding n _) =
  prim'handleSetEncoding (handleNumber h) n >>= check "hSetEncoding" h

hSetBinaryMode :: Handle -> Bool -> IO ()
hSetBinaryMode h binary =
  prim'handleSetEncoding (handleNumber h) (case if binary then char8 else utf8 of Prim'TextEncoding n _ -> n)
    >>= check "hSetBinaryMode" h

hWaitForInput :: Handle -> Int -> IO Bool
hWaitForInput h ms = do
  ensureNotLazy "hWaitForInput" h
  rc <- prim'hWait (handleNumber h) ms
  check "hWaitForInput" h rc
  return (rc == 1)

-- Writes the first `len` bytes.
hPutBytes :: String -> Handle -> Prim'Bytes -> Int -> IO ()
hPutBytes loc h b len = prim'hPutBytes (handleNumber h) b len >>= check loc h

-- Bytes that were read, and the number of them.
data Input = Input Prim'Bytes Int

-- The rest of the input. The handle is closed.
hGetBytes :: String -> Handle -> IO Prim'Bytes
hGetBytes loc h = do
  ensureNotLazy loc h
  part <- prim'bytesNew 32768
  whole <- prim'bytesNew 32768
  case readParts loc h part whole 0 of
    Input b len -> hClose h >> exact b len

-- Reads into `whole`, which has `len` bytes, until the end of the input.
readParts :: String -> Handle -> Prim'Bytes -> Prim'Bytes -> Int -> Input
readParts loc !h !part !whole !len = case prim'runIO (prim'hGetSomeInto (handleNumber h) part 32768) of
  !got -> if got < 0
    then throw (handleError loc h got)
    else if got == 0
      then Input whole len
      else
        let !into = if len + got <= prim'bytesLen whole then whole else grown whole len (prim'bytesLen whole * 2)
         in prim'seq (prim'runIO (prim'bytesCopy into len part 0 got)) (readParts loc h part into (len + got))

exact :: Prim'Bytes -> Int -> IO Prim'Bytes
exact b len
  | len == prim'bytesLen b = return b
  | otherwise = do
      b' <- prim'bytesNew len
      prim'bytesCopy b' 0 b 0 len
      return b'

-- The bytes of a file. It needs no handle (ADR 0140).
readBytes :: String -> FilePath -> IO Prim'Bytes
readBytes loc path = do
  name <- encodePath path
  size <- prim'fileSize name
  if size < 0
    then throwIO (ioErrFromCode loc (Just path) size)
    else do
      buf <- prim'bytesNew size
      got <- if size == 0 then return 0 else prim'readFileInto name buf size
      if got < 0 then throwIO (ioErrFromCode loc (Just path) got) else exact buf got

-- Strings --------------------------------------------------------------------------------

putStr :: String -> IO ()
putStr s = writeText PutStr stdout s

-- One write: nothing of the line is written if the string fails.
putStrLn :: String -> IO ()
putStrLn s = writeText PutStrLn stdout (s ++ "\n")

print :: Show a => a -> IO ()
print x = putStrLn (show x)

hPutStr :: Handle -> String -> IO ()
hPutStr h s = writeText HPutStr h s

hPutStrLn :: Handle -> String -> IO ()
hPutStrLn h s = writeText HPutStrLn h (s ++ "\n")

hGetContents' :: Handle -> IO String
hGetContents' h = do
  enc <- prim'handleEncoding (handleNumber h)
  check "hGetContents'" h enc
  b <- hGetBytes "hGetContents'" h
  decodeOrThrow "hGetContents'" (Just h) (Just (handleName h)) enc b

readFile :: FilePath -> IO String
readFile path = readBytes "readFile" path >>= decodeOrThrow "readFile" Nothing (Just path) 0

-- An owned handle stays open until the lazy contents reach EOF or fail (ADR 0379).
readFileLazy :: FilePath -> IO String
readFileLazy path = do
  h <- openFile path ReadMode
  lazyContents True h `catch` closeAndThrow h

closeAndThrow :: Handle -> IOException -> IO a
closeAndThrow h e = do
  hClose h `catch` ignoreCloseError
  throwIO e
  where
    ignoreCloseError :: IOException -> IO ()
    ignoreCloseError _ = return ()

writeFile :: FilePath -> String -> IO ()
writeFile path s = withFile path WriteMode (\h -> writeText WriteFile h s)

appendFile :: FilePath -> String -> IO ()
appendFile path s = withFile path AppendMode (\h -> writeText AppendFile h s)

putChar :: Char -> IO ()
putChar c = putStr [c]

-- Characters and lines are read byte by byte: `Data.ByteString` gets what follows them.
hGetChar :: Handle -> IO Char
hGetChar h = do
  ensureNotLazy "hGetChar" h
  enc <- prim'handleEncoding (handleNumber h)
  check "hGetChar" h enc
  one <- prim'bytesNew 1
  char <- prim'bytesNew 4
  return $! readChar h enc one char 0

-- The character that starts with the `len` bytes of `char`.
readChar :: Handle -> Int -> Prim'Bytes -> Prim'Bytes -> Int -> Char
readChar !h !enc !one !char !len = case prim'runIO (prim'hGetSomeInto (handleNumber h) one 1) of
  !got -> if got < 0
    then throw (handleError "hGetChar" h got)
    else if got == 0
      then (if len == 0 then throw (handleError "hGetChar" h (-11)) else failed)
      else prim'seq (prim'runIO (prim'bytesCopy char len one 0 1)) (
        if enc == 2 then prim'chr first else case charLen char (len + 1) 0 of
          0 ->
            if cutChar char (len + 1) 0
              then readChar h enc one char (len + 1)
              -- The bytes after the first cannot go back to the handle.
              else if enc == 1 && len == 0 then prim'chr (0xDC00 + first) else failed
          width -> charOf char 0 width)
  where
    first = prim'bytesGet char 0
    failed = throw (undecodable "hGetChar" (Just h) (Just (handleName h)) first)

hGetLine :: Handle -> IO String
hGetLine h = do
  ensureNotLazy "hGetLine" h
  enc <- prim'handleEncoding (handleNumber h)
  check "hGetLine" h enc
  one <- prim'bytesNew 1
  line <- prim'bytesNew 128
  case readLine h one line 0 of
    Input b len -> exact b len >>= decodeOrThrow "hGetLine" (Just h) (Just (handleName h)) enc

-- Reads into `line`, which has `len` bytes, until a line feed or the end of the input.
readLine :: Handle -> Prim'Bytes -> Prim'Bytes -> Int -> Input
readLine !h !one !line !len = case prim'runIO (prim'hGetSomeInto (handleNumber h) one 1) of
  !got -> if got < 0
    then throw (handleError "hGetLine" h got)
    else if got == 0
      then (if len == 0 then throw (handleError "hGetLine" h (-11)) else Input line len)
      else if prim'bytesGet one 0 == 10
        then Input line len
        else
          let !into = if len < prim'bytesLen line then line else grown line len (len * 2)
           in prim'seq (prim'runIO (prim'bytesCopy into len one 0 1)) (readLine h one into (len + 1))

-- Reads when the list is needed. The end of the input closes the handle.
hGetContents :: Handle -> IO String
hGetContents = lazyContents False

lazyContents :: Bool -> Handle -> IO String
lazyContents closeOnError h = do
  ensureNotLazy "hGetContents" h
  prim'hCheck (handleNumber h) 0 >>= check "hGetContents" h
  enc <- prim'handleEncoding (handleNumber h)
  check "hGetContents" h enc
  let !n = handleNumber h
  -- Another thread can have taken the input since the first look.
  mine <- updateLazyHandles (\handles -> if n `elem` handles then Nothing else Just (n : handles))
  if mine then return () else throwIO (semiClosed "hGetContents" h)
  empty <- prim'bytesNew 1
  return (lazyChars closeOnError h enc False empty 0 0)

-- The characters from `i` to `len`, and those of the input that follows unless it `ended`.
lazyChars :: Bool -> Handle -> Int -> Bool -> Prim'Bytes -> Int -> Int -> String
lazyChars closeOnError h enc ended b len i
  | i >= len = if ended then [] else lazyMore closeOnError h enc b len i
  | enc == 2 = prim'chr first : lazyChars closeOnError h enc ended b len (i + 1)
  | otherwise = case charLen b len i of
      0 ->
        if not ended && cutChar b len i
          then lazyMore closeOnError h enc b len i
          else if enc == 1
            then prim'chr (0xDC00 + first) : lazyChars closeOnError h enc ended b len (i + 1)
            else lazyReadError (closeOnError && not ended) h (undecodable "hGetContents" (Just h) (Just (handleName h)) first)
      width -> charOf b i width : lazyChars closeOnError h enc ended b len (i + width)
  where
    first = prim'bytesGet b i

-- Reads once, after the bytes from `i` to `len`.
lazyMore :: Bool -> Handle -> Int -> Prim'Bytes -> Int -> Int -> String
lazyMore closeOnError h enc b len i = case prim'runIO (prim'bytesNew 4096) of
  !part -> case prim'runIO (prim'hGetSomeInto (handleNumber h) part 4096) of
    !got -> if got == (-9)
      then lazyReadError closeOnError h (IOError (Just h) IllegalOperation "hGetContents" "delayed read on closed handle" Nothing (Just (handleName h)))
      else if got < 0
        then lazyReadError closeOnError h (handleError "hGetContents" h got)
        else if got == 0
          then prim'seq (prim'runIO (hClose h)) (lazyChars closeOnError h enc True b len i)
          else if i == len
            then lazyChars closeOnError h enc False part got 0
            else case prim'runIO (prim'bytesNew (len - i + got)) of
              !joined -> prim'seq (prim'runIO (prim'bytesCopy joined 0 b i (len - i)))
                (prim'seq (prim'runIO (prim'bytesCopy joined (len - i) part 0 got))
                  (lazyChars closeOnError h enc False joined (len - i + got) 0))

lazyReadError :: Bool -> Handle -> IOException -> a
lazyReadError closeOnError h e =
  if closeOnError then prim'runIO (closeAndThrow h e) else throw e

getChar :: IO Char
getChar = hGetChar stdin

getLine :: IO String
getLine = hGetLine stdin

getContents :: IO String
getContents = hGetContents stdin

interact :: (String -> String) -> IO ()
interact f = getContents >>= putStr . f
