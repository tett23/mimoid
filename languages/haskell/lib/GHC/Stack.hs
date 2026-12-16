-- GHC.Stack (ADR 0069).
module GHC.Stack
  ( HasCallStack
  , CallStack
  , emptyCallStack
  ) where

data CallStack = EmptyCallStack
type HasCallStack = CallStack

emptyCallStack :: CallStack
emptyCallStack = EmptyCallStack
