-- The `NFData` instances of Data.Sequence (ADR 0211), from containers 0.7. A program loads
-- this module when it loads both that type and Control.DeepSeq.Internal.
module Control.DeepSeq.Sequence () where

import Control.DeepSeq.Internal (NFData (rnf))
import Data.Sequence.Internal (Digit (..), Elem (..), FingerTree (..), Node (..), Seq (..))

instance NFData a => NFData (Seq a) where
  rnf (Seq xs) = rnf xs

instance NFData a => NFData (FingerTree a) where
  rnf EmptyT = ()
  rnf (Single x) = rnf x
  rnf (Deep _ pr m sf) = rnf pr `seq` rnf sf `seq` rnf m

instance NFData a => NFData (Digit a) where
  rnf (One a) = rnf a
  rnf (Two a b) = rnf a `seq` rnf b
  rnf (Three a b c) = rnf a `seq` rnf b `seq` rnf c
  rnf (Four a b c d) = rnf a `seq` rnf b `seq` rnf c `seq` rnf d

instance NFData a => NFData (Node a) where
  rnf (Node2 _ a b) = rnf a `seq` rnf b
  rnf (Node3 _ a b c) = rnf a `seq` rnf b `seq` rnf c

instance NFData a => NFData (Elem a) where
  rnf (Elem x) = rnf x
