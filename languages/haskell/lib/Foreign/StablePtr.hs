-- Foreign.StablePtr (ADR 0184). The table of the C runtime keeps the value alive; C
-- cannot dereference the pointer.
module Foreign.StablePtr
  ( StablePtr
  , newStablePtr
  , deRefStablePtr
  , freeStablePtr
  , castStablePtrToPtr
  , castPtrToStablePtr
  ) where

import Foreign.Ptr (Ptr, castPtr)
import Foreign.Storable (Storable (..))
import GHC.Exts (Any)
import Unsafe.Coerce (unsafeCoerce)

newtype StablePtr a = StablePtr (Ptr ())

foreign import ccall unsafe "mimoid_ffi_stable_new" c_new :: Any -> IO (Ptr ())
foreign import ccall unsafe "mimoid_ffi_stable_get" c_get :: Ptr () -> IO Any
foreign import ccall unsafe "mimoid_ffi_stable_free" c_free :: Ptr () -> IO ()

newStablePtr :: a -> IO (StablePtr a)
newStablePtr x = fmap StablePtr (c_new (unsafeCoerce x))

deRefStablePtr :: StablePtr a -> IO a
deRefStablePtr (StablePtr p) = c_get p >>= \x -> pure (unsafeCoerce x)

freeStablePtr :: StablePtr a -> IO ()
freeStablePtr (StablePtr p) = c_free p

castStablePtrToPtr :: StablePtr a -> Ptr ()
castStablePtrToPtr (StablePtr p) = p

castPtrToStablePtr :: Ptr () -> StablePtr a
castPtrToStablePtr = StablePtr

instance Eq (StablePtr a) where
  StablePtr a == StablePtr b = a == b

instance Storable (StablePtr a) where
  sizeOf _ = 8
  alignment _ = 8
  peek p = fmap StablePtr (peek (castPtr p))
  poke p (StablePtr x) = poke (castPtr p) x
