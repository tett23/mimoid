-- Foreign.Marshal.Array (ADR 0184).
module Foreign.Marshal.Array
  ( mallocArray
  , mallocArray0
  , allocaArray
  , allocaArray0
  , peekArray
  , peekArray0
  , pokeArray
  , pokeArray0
  , newArray
  , newArray0
  , withArray
  , withArray0
  , withArrayLen
  , withArrayLen0
  , copyArray
  , moveArray
  , lengthArray0
  , advancePtr
  ) where

import Foreign.Marshal.Alloc (allocaBytes, mallocBytes)
import Foreign.Marshal.Utils (copyBytes, moveBytes)
import Foreign.Ptr (Ptr, plusPtr)
import Foreign.Storable (Storable (..))

-- The size of what a pointer points to.
elemSize :: Storable a => Ptr a -> Int
elemSize p = sizeOf (target p)

target :: Ptr a -> a
target _ = undefined

mallocArray :: Storable a => Int -> IO (Ptr a)
mallocArray = mallocFor undefined

mallocFor :: Storable b => b -> Int -> IO (Ptr b)
mallocFor x n = mallocBytes (n * sizeOf x)

mallocArray0 :: Storable a => Int -> IO (Ptr a)
mallocArray0 n = mallocArray (n + 1)

allocaArray :: Storable a => Int -> (Ptr a -> IO b) -> IO b
allocaArray = allocaFor undefined

allocaFor :: Storable c => c -> Int -> (Ptr c -> IO d) -> IO d
allocaFor x n = allocaBytes (n * sizeOf x)

allocaArray0 :: Storable a => Int -> (Ptr a -> IO b) -> IO b
allocaArray0 n = allocaArray (n + 1)

peekArray :: Storable a => Int -> Ptr a -> IO [a]
peekArray n p = go (n - 1) []
  where
    go i acc =
      if i < 0
        then pure acc
        else peek (advancePtr p i) >>= \x -> x `seq` go (i - 1) (x : acc)

peekArray0 :: (Storable a, Eq a) => a -> Ptr a -> IO [a]
peekArray0 end p = lengthArray0 end p >>= \n -> peekArray n p

pokeArray :: Storable a => Ptr a -> [a] -> IO ()
pokeArray p xs = case xs of
  [] -> pure ()
  y : ys -> poke p y >> pokeArray (advancePtr p 1) ys

pokeArray0 :: Storable a => a -> Ptr a -> [a] -> IO ()
pokeArray0 end p xs = pokeArray p (xs ++ [end])

newArray :: Storable a => [a] -> IO (Ptr a)
newArray xs = mallocArray (length xs) >>= \p -> pokeArray p xs >> pure p

newArray0 :: Storable a => a -> [a] -> IO (Ptr a)
newArray0 end xs = newArray (xs ++ [end])

withArray :: Storable a => [a] -> (Ptr a -> IO b) -> IO b
withArray xs f = withArrayLen xs (\_ p -> f p)

withArray0 :: Storable a => a -> [a] -> (Ptr a -> IO b) -> IO b
withArray0 end xs f = withArrayLen0 end xs (\_ p -> f p)

withArrayLen :: Storable a => [a] -> (Int -> Ptr a -> IO b) -> IO b
withArrayLen xs f =
  let n = length xs
   in allocaArray n (\p -> pokeArray p xs >> f n p)

withArrayLen0 :: Storable a => a -> [a] -> (Int -> Ptr a -> IO b) -> IO b
withArrayLen0 end xs f = withArrayLen (xs ++ [end]) (\n p -> f (n - 1) p)

copyArray :: Storable a => Ptr a -> Ptr a -> Int -> IO ()
copyArray dst src n = copyBytes dst src (n * elemSize dst)

moveArray :: Storable a => Ptr a -> Ptr a -> Int -> IO ()
moveArray dst src n = moveBytes dst src (n * elemSize dst)

lengthArray0 :: (Storable a, Eq a) => a -> Ptr a -> IO Int
lengthArray0 end p = go 0
  where
    go i = peek (advancePtr p i) >>= \x -> if x == end then pure i else go (i + 1)

advancePtr :: Storable a => Ptr a -> Int -> Ptr a
advancePtr p n = plusPtr p (n * elemSize p)
