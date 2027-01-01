-- Scratch prototype: run only the explicitly reviewed local fixtures.
{-# LANGUAGE LambdaCase #-}
module Main where

import Control.Monad (foldM)
import Control.Monad.IO.Class (liftIO)
import Data.Char (isAscii)
import Data.Data (Data, cast, gmapM, gmapQ)
import Data.IORef
import Data.List (isInfixOf, isPrefixOf, sortOn)
import Data.Ord (Down(..))
import qualified Data.Map.Strict as Map
import GHC
import GHC.Data.FastString (unpackFS)
import GHC.Driver.Env (HscEnv(..))
import GHC.Driver.Hooks (Hooks(..))
import GHC.Driver.Session (GhcLink(NoLink), gopt_set, GeneralFlag(Opt_ForceRecomp))
import GHC.Parser.Annotation (getLocA)
import GHC.Tc.Gen.Splice (defaultRunMeta)
import GHC.Tc.Types (TcM)
import GHC.Tc.Utils.Monad (getSrcSpanM)
import GHC.Types.Meta (MetaHook, MetaRequest(..), metaRequestD, metaRequestE)
import GHC.Types.Name (Name, nameModule_maybe, nameOccName)
import GHC.Types.Name.Occurrence (mkVarOcc, occNameString)
import GHC.Types.Name.Reader (RdrName(..))
import GHC.Types.SrcLoc
import GHC.Unit.Module (getModule, moduleName, moduleNameString, mkModuleName)
import GHC.Utils.Outputable (ppr, showSDocUnsafe)
import System.Directory (canonicalizePath)
import System.Environment (getArgs)

data Edit = Edit Int Int String

namesIn :: Data a => (RdrName -> IO RdrName) -> a -> IO a
namesIn change a = case cast a of
  Nothing -> gmapM (namesIn change) a
  Just name -> do
    rewritten <- change name
    maybe (fail "name rewrite changed AST type") pure (cast rewritten)

patternBinders :: Data a => a -> [Name]
patternBinders node =
  [name | Just (VarPat _ located) <- [cast node :: Maybe (Pat GhcPs)]
        , Exact name <- [unLoc located]]
  ++ concat (gmapQ patternBinders node)

rewriteNames :: Module -> LHsExpr GhcPs -> IO (LHsExpr GhcPs)
rewriteNames own tree = do
  fresh <- newIORef Map.empty
  let localNames = patternBinders tree
      original origin occ
        | origin == own = pure (Qual (moduleName own) occ)
        | moduleNameString (moduleName origin) == "GHC.Internal.Num"
        , occNameString occ == "+" = pure (Qual (mkModuleName "Prelude") occ)
        | otherwise = fail ("unmapped name origin: " ++ showSDocUnsafe (ppr origin))
      rename (Orig origin occ) = original origin occ
      rename (Exact name) = case nameModule_maybe name of
        Just origin -> original origin (nameOccName name)
        Nothing
          | name `elem` localNames -> atomicModifyIORef' fresh $ \known ->
              case Map.lookup name known of
                Just existing -> (known, existing)
                Nothing ->
                  let new = Unqual (mkVarOcc ("mimoid_th_" ++ show (Map.size known)))
                  in (Map.insert name new known, new)
          | otherwise -> fail "generated exact name has no supported local binder"
      rename n = fail ("unresolved generated name: " ++ showSDocUnsafe (ppr n))
  namesIn rename tree

-- Fixtures are ASCII with no tabs. Source locations are therefore character offsets.
toEdit :: FilePath -> String -> SrcSpan -> String -> (String -> Bool) -> IO Edit
toEdit input source (RealSrcSpan span _) output valid = do
  original <- canonicalizePath (unpackFS (srcSpanFile span))
  if original == input then pure () else fail "splice belongs to another module's source"
  let rowOffsets = scanl (\n line -> n + length line + 1) 0 (lines source)
      offset row col = rowOffsets !! (row - 1) + col - 1
      start = offset (srcSpanStartLine span) (srcSpanStartCol span)
      end = offset (srcSpanEndLine span) (srcSpanEndCol span)
  if valid (take (end - start) (drop start source))
    then pure (Edit start end output)
    else fail "the GHC source span does not identify an admitted splice"
toEdit _ _ _ _ _ = fail "splice has no real source location"

capture :: FilePath -> String -> IORef [Edit] -> MetaHook TcM
capture input source edits request expr = case request of
  MetaE done -> do
    expanded <- metaRequestE defaultRunMeta expr
    own <- getModule
    span <- getSrcSpanM
    liftIO $ do
      rewritten <- rewriteNames own expanded
      edit <- toEdit input source span ("(" ++ showSDocUnsafe (ppr rewritten) ++ ")")
        ("$(" `isPrefixOf`)
      modifyIORef' edits (edit :)
    pure (done expanded)
  MetaD done -> do
    expanded <- metaRequestD defaultRunMeta expr
    liftIO $ do
      if null expanded then pure () else fail "nonempty declaration splice"
      edit <- toEdit input source (getLocA expr) "" (== "return []")
      modifyIORef' edits (edit :)
    pure (done expanded)
  _ -> fail "unsupported splice kind"

finish :: String -> [Edit] -> IO String
finish source edits = do
  let sorted = sortOn (\(Edit start _ _) -> Down start) edits
  (expanded, _) <- foldM replace (source, length source) sorted
  pure $ unlines $ filter (\line -> line /= "{-# LANGUAGE TemplateHaskell #-}"
    && not ("import Language.Haskell.TH" `isPrefixOf` line)) (lines expanded)
  where
    replace (text, limit) (Edit start end replacement)
      | start <= end && end <= limit =
          pure (take start text ++ replacement ++ drop end text, start)
      | otherwise = fail "overlapping splice locations"

main :: IO ()
main = do
  [libdir, path, work, output] <- getArgs
  input <- canonicalizePath path
  source <- readFile input
  if all (\c -> isAscii c && c /= '\t') source
    && not ("mimoid_th_" `isInfixOf` source)
    && not ("NoImplicitPrelude" `isInfixOf` source)
    then pure () else fail "input outside the prototype's source subset"
  edits <- newIORef []
  runGhc (Just libdir) $ do
    flags <- getSessionDynFlags
    _ <- setSessionDynFlags (gopt_set flags Opt_ForceRecomp)
      { ghcLink = NoLink, objectDir = Just work, hiDir = Just work, stubDir = Just work }
    session <- getSession
    setSession session{hsc_hooks = (hsc_hooks session){runMetaHook = Just (capture input source edits)}}
    target <- guessTarget input Nothing Nothing
    setTargets [target]
    load LoadAllTargets >>= \case
      Succeeded -> pure ()
      Failed -> fail "GHC load failed"
  readIORef edits >>= finish source >>= writeFile output
