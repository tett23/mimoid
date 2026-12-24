module M where
import Control.Exception
data E = E Int deriving (Show)
instance Exception E
