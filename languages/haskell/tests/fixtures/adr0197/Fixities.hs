-- Writes the fixity of every exported name that is not `infixl 9`, for the modules named on
-- the command line that GHC has: `<module> <name> <infixl|infixr|infix> <precedence>`
-- (ADR 0197). A module that GHC has gets a line of its name alone.
--
-- The committed fixities.txt is the output with GHC 9.10.3 for the modules of mimoid's base
-- library:
--
--   ghc-9.10.3 -package ghc Fixities.hs
--   ./Fixities "$(ghc-9.10.3 --print-libdir)" <module>... > fixities.txt
module Main (main) where

import Control.Monad (forM_)
import Control.Monad.Catch (SomeException, try)
import Control.Monad.IO.Class (liftIO)
import Data.List (sort)
import GHC
import GHC.Types.Fixity (Fixity (..), FixityDirection (..))
import GHC.Types.Name (getOccString)
import System.Environment (getArgs)

main :: IO ()
main = do
  libdir : names <- getArgs
  runGhc (Just libdir) $ do
    getSessionDynFlags >>= setSessionDynFlags
    forM_ names $ \name -> do
      found <- try (lookupModule (mkModuleName name) Nothing)
      case found :: Either SomeException Module of
        Left _ -> pure ()
        Right m -> do
          info <- getModuleInfo m
          rows <- mapM (row name) (maybe [] modInfoExports info)
          liftIO (mapM_ putStrLn (name : sort (concat rows)))

row :: GhcMonad m => String -> Name -> m [String]
row modName n = do
  info <- getInfo False n
  pure
    [ unwords [modName, getOccString n, keyword dir, show prec]
    | Just (_, Fixity _ prec dir, _, _, _) <- [info]
    , (keyword dir, prec) /= ("infixl", 9)
    ]

keyword :: FixityDirection -> String
keyword InfixL = "infixl"
keyword InfixR = "infixr"
keyword InfixN = "infix"
