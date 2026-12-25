-- The classes Alternative and MonadPlus (ADR 0214), below Control.Applicative and Control.Monad,
-- which export them. Control.Applicative needs both for WrappedMonad.
module GHC.Internal.Base (Alternative (..), MonadPlus (..)) where

import Data.Proxy (Proxy (..))
import GHC.Internal.Exception (IOException (..), catch, ioError, userError)
import Prelude

infixl 3 <|>

class Applicative f => Alternative f where
  empty :: f a
  (<|>) :: f a -> f a -> f a
  some :: f a -> f [a]
  many :: f a -> f [a]
  some v = some_v
    where
      many_v = some_v <|> pure []
      some_v = (:) <$> v <*> many_v
  many v = many_v
    where
      many_v = some_v <|> pure []
      some_v = (:) <$> v <*> many_v

class (Alternative m, Monad m) => MonadPlus m where
  mzero :: m a
  mzero = empty
  mplus :: m a -> m a -> m a
  mplus = (<|>)

instance Alternative Maybe where
  empty = Nothing
  Nothing <|> r = r
  l <|> _ = l

instance Alternative [] where
  empty = []
  (<|>) = (++)

instance Alternative Proxy where
  empty = Proxy
  _ <|> _ = Proxy

-- Only an IOException makes the second action run.
instance Alternative IO where
  empty = ioError (userError "mzero")
  m <|> n = m `catch` \e -> case e of IOException _ _ _ _ _ -> n

instance MonadPlus Maybe

instance MonadPlus []

instance MonadPlus Proxy

instance MonadPlus IO
