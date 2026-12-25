-- Control.Arrow (ADR 0069, ADR 0197, ADR 0214), from base 4.20.2.0.
module Control.Arrow
  ( Arrow (..)
  , Kleisli (..)
  , returnA
  , (^>>)
  , (>>^)
  , (>>>)
  , (<<<)
  , (<<^)
  , (^<<)
  , ArrowZero (..)
  , ArrowPlus (..)
  , ArrowChoice (..)
  , ArrowApply (..)
  , ArrowMonad (..)
  , leftApp
  , ArrowLoop (..)
  ) where

import Control.Monad (liftM)
import Control.Monad.Fix (MonadFix (..))
import GHC.Internal.Control.Arrow
import Prelude

instance MonadFix m => ArrowLoop (Kleisli m) where
  loop (Kleisli f) = Kleisli (\b -> liftM fst (mfix (\x -> f (b, snd x))))
