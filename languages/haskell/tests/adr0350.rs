//! ADR 0350: load mtl 2.3.1 instances by transformer via `INSTANCE_TABLES`.

use mimoid_hs::program::{check_program, compile_program};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn loaded_mtl_instances(sources: &[(&str, &str)]) -> Vec<String> {
    let inputs: Vec<SourceText> = sources
        .iter()
        .map(|(path, src)| SourceText::utf8(*path, *src))
        .collect();
    let mods = check_program(&inputs).expect("check_program");
    let mut names: Vec<String> = mods
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| n.starts_with("GHC.Internal.Mtl."))
        .collect();
    names.sort();
    names
}

/// I1: every class/transformer pair in mtl 2.3.1 resolves its instance when both are imported.
#[test]
fn adr0350_i1_every_instance_is_found() {
    let src = r#"module Main where
import Control.Monad.Accum (MonadAccum, add)
import Control.Monad.Cont.Class (MonadCont, callCC, liftCallCC)
import Control.Monad.Error.Class (MonadError, throwError)
import Control.Monad.RWS.Class (MonadRWS)
import Control.Monad.Reader.Class (MonadReader, ask)
import Control.Monad.Select (MonadSelect, select)
import Control.Monad.State.Class (MonadState, get)
import Control.Monad.Writer.Class (MonadWriter, tell)
import qualified Control.Monad.Trans.Accum as Accum
import qualified Control.Monad.Trans.Cont as Cont
import qualified Control.Monad.Trans.Except as Except
import qualified Control.Monad.Trans.Identity as Id
import qualified Control.Monad.Trans.Maybe as Maybe
import qualified Control.Monad.Trans.RWS.CPS as RWSC
import qualified Control.Monad.Trans.RWS.Lazy as RWSL
import qualified Control.Monad.Trans.RWS.Strict as RWSS
import qualified Control.Monad.Trans.Reader as Reader
import qualified Control.Monad.Trans.Select as Select
import qualified Control.Monad.Trans.State.Lazy as StateL
import qualified Control.Monad.Trans.State.Strict as StateS
import qualified Control.Monad.Trans.Writer.CPS as WriterC
import qualified Control.Monad.Trans.Writer.Lazy as WriterL
import qualified Control.Monad.Trans.Writer.Strict as WriterS
import Data.Functor.Identity (Identity)
import Data.Kind (Type)

st_c :: MonadState s m => m s -> Cont.ContT r m s
st_c = undefined
st_e :: MonadState s m => m s -> Except.ExceptT e m s
st_e = undefined
st_i :: MonadState s m => m s -> Id.IdentityT m s
st_i = undefined
st_m :: MonadState s m => m s -> Maybe.MaybeT m s
st_m = undefined
st_r :: MonadState s m => m s -> Reader.ReaderT r m s
st_r = undefined
st_sl :: StateL.StateT s Identity s
st_sl = get
st_ss :: StateS.StateT s Identity s
st_ss = get
st_wl :: (Monoid w, MonadState s m) => m s -> WriterL.WriterT w m s
st_wl = undefined
st_ws :: (Monoid w, MonadState s m) => m s -> WriterS.WriterT w m s
st_ws = undefined
st_wc :: (Monoid w, MonadState s m) => m s -> WriterC.WriterT w m s
st_wc = undefined
st_rl :: (Monoid w, Monad m) => RWSL.RWST r w s m s
st_rl = get
st_rs :: (Monoid w, Monad m) => RWSS.RWST r w s m s
st_rs = get
st_rc :: (Monoid w, Monad m) => RWSC.RWST r w s m s
st_rc = get
st_ac :: (Monoid w, MonadState s m) => m s -> Accum.AccumT w m s
st_ac = undefined
st_se :: MonadState s m => m s -> Select.SelectT r m s
st_se = undefined

useState :: (
    (Cont.ContT r (StateS.StateT Int Identity) Int),
    (Except.ExceptT String (StateS.StateT Int Identity) Int),
    (Id.IdentityT (StateS.StateT Int Identity) Int),
    (Maybe.MaybeT (StateS.StateT Int Identity) Int),
    (Reader.ReaderT () (StateS.StateT Int Identity) Int),
    (WriterL.WriterT String (StateS.StateT Int Identity) Int),
    (WriterS.WriterT String (StateS.StateT Int Identity) Int),
    (WriterC.WriterT String (StateS.StateT Int Identity) Int),
    (Accum.AccumT String (StateS.StateT Int Identity) Int),
    (Select.SelectT () (StateS.StateT Int Identity) Int)
  )
useState = (get, get, get, get, get, get, get, get, get, get)

useReader :: (
    (Accum.AccumT String (Reader.ReaderT Int Identity) Int),
    (Cont.ContT r (Reader.ReaderT Int Identity) Int),
    (Except.ExceptT String (Reader.ReaderT Int Identity) Int),
    (Id.IdentityT (Reader.ReaderT Int Identity) Int),
    (Maybe.MaybeT (Reader.ReaderT Int Identity) Int),
    (RWSL.RWST Int String () Identity Int),
    (RWSS.RWST Int String () Identity Int),
    (RWSC.RWST Int String () Identity Int),
    (Select.SelectT () (Reader.ReaderT Int Identity) Int),
    (StateL.StateT () (Reader.ReaderT Int Identity) Int),
    (StateS.StateT () (Reader.ReaderT Int Identity) Int),
    (WriterL.WriterT String (Reader.ReaderT Int Identity) Int),
    (WriterS.WriterT String (Reader.ReaderT Int Identity) Int),
    (WriterC.WriterT String (Reader.ReaderT Int Identity) Int)
  )
useReader = (ask, ask, ask, ask, ask, ask, ask, ask, ask, ask, ask, ask, ask, ask)

useWriter :: (
    (Accum.AccumT String (WriterS.WriterT String Identity) ()),
    (Except.ExceptT String (WriterS.WriterT String Identity) ()),
    (Id.IdentityT (WriterS.WriterT String Identity) ()),
    (Maybe.MaybeT (WriterS.WriterT String Identity) ()),
    (RWSL.RWST () String () Identity ()),
    (RWSS.RWST () String () Identity ()),
    (RWSC.RWST () String () Identity ()),
    (Reader.ReaderT () (WriterS.WriterT String Identity) ()),
    (StateL.StateT () (WriterS.WriterT String Identity) ()),
    (StateS.StateT () (WriterS.WriterT String Identity) ())
  )
useWriter = (tell "", tell "", tell "", tell "", tell "", tell "", tell "", tell "", tell "", tell "")

useError :: (
    (Accum.AccumT String (Except.ExceptT String Identity) ()),
    (Id.IdentityT (Except.ExceptT String Identity) ()),
    (Maybe.MaybeT (Except.ExceptT String Identity) ()),
    (RWSL.RWST () String () (Except.ExceptT String Identity) ()),
    (RWSS.RWST () String () (Except.ExceptT String Identity) ()),
    (RWSC.RWST () String () (Except.ExceptT String Identity) ()),
    (Reader.ReaderT () (Except.ExceptT String Identity) ()),
    (StateL.StateT () (Except.ExceptT String Identity) ()),
    (StateS.StateT () (Except.ExceptT String Identity) ()),
    (WriterL.WriterT String (Except.ExceptT String Identity) ()),
    (WriterS.WriterT String (Except.ExceptT String Identity) ()),
    (WriterC.WriterT String (Except.ExceptT String Identity) ())
  )
useError = (throwError "", throwError "", throwError "", throwError "", throwError "", throwError "", throwError "", throwError "", throwError "", throwError "", throwError "", throwError "")

useCont :: (
    (Accum.AccumT String (Cont.ContT () Identity) ()),
    (Except.ExceptT String (Cont.ContT () Identity) ()),
    (Id.IdentityT (Cont.ContT () Identity) ()),
    (Maybe.MaybeT (Cont.ContT () Identity) ()),
    (RWSL.RWST () String () (Cont.ContT () Identity) ()),
    (RWSS.RWST () String () (Cont.ContT () Identity) ()),
    (RWSC.RWST () String () (Cont.ContT () Identity) ()),
    (Reader.ReaderT () (Cont.ContT () Identity) ()),
    (StateL.StateT () (Cont.ContT () Identity) ()),
    (StateS.StateT () (Cont.ContT () Identity) ()),
    (WriterL.WriterT String (Cont.ContT () Identity) ()),
    (WriterS.WriterT String (Cont.ContT () Identity) ()),
    (WriterC.WriterT String (Cont.ContT () Identity) ())
  )
useCont = (
    callCC (\_ -> pure ()), callCC (\_ -> pure ()), callCC (\_ -> pure ()),
    callCC (\_ -> pure ()), callCC (\_ -> pure ()), callCC (\_ -> pure ()),
    callCC (\_ -> pure ()), callCC (\_ -> pure ()), callCC (\_ -> pure ()),
    callCC (\_ -> pure ()), callCC (\_ -> pure ()), callCC (\_ -> pure ()),
    callCC (\_ -> pure ())
  )

useRWS :: (MonadRWS Int String Bool m) => proxy m -> Int
useRWS _ = 0

data Proxy1 (m :: Type -> Type) = Proxy1

useRWSInsts :: (Int, Int, Int)
useRWSInsts = (
    useRWS (Proxy1 :: Proxy1 (Except.ExceptT String (RWSS.RWST Int String Bool Identity))),
    useRWS (Proxy1 :: Proxy1 (Id.IdentityT (RWSS.RWST Int String Bool Identity))),
    useRWS (Proxy1 :: Proxy1 (Maybe.MaybeT (RWSS.RWST Int String Bool Identity)))
  )

useAccum :: (
    (Cont.ContT () (Accum.AccumT String Identity) ()),
    (Except.ExceptT String (Accum.AccumT String Identity) ()),
    (Id.IdentityT (Accum.AccumT String Identity) ()),
    (Maybe.MaybeT (Accum.AccumT String Identity) ()),
    (RWSL.RWST () String () (Accum.AccumT String Identity) ()),
    (RWSS.RWST () String () (Accum.AccumT String Identity) ()),
    (RWSC.RWST () String () (Accum.AccumT String Identity) ()),
    (Reader.ReaderT () (Accum.AccumT String Identity) ()),
    (Select.SelectT () (Accum.AccumT String Identity) ()),
    (StateL.StateT () (Accum.AccumT String Identity) ()),
    (StateS.StateT () (Accum.AccumT String Identity) ()),
    (WriterL.WriterT String (Accum.AccumT String Identity) ()),
    (WriterS.WriterT String (Accum.AccumT String Identity) ()),
    (WriterC.WriterT String (Accum.AccumT String Identity) ())
  )
useAccum = (
    add "", add "", add "", add "", add "", add "", add "",
    add "", add "", add "", add "", add "", add "", add ""
  )

useSelect :: (
    (Accum.AccumT String (Select.SelectT () Identity) ()),
    (Cont.ContT () (Select.SelectT () Identity) ()),
    (Except.ExceptT String (Select.SelectT () Identity) ()),
    (Id.IdentityT (Select.SelectT () Identity) ()),
    (Maybe.MaybeT (Select.SelectT () Identity) ()),
    (RWSL.RWST () String () (Select.SelectT () Identity) ()),
    (RWSS.RWST () String () (Select.SelectT () Identity) ()),
    (RWSC.RWST () String () (Select.SelectT () Identity) ()),
    (Reader.ReaderT () (Select.SelectT () Identity) ()),
    (StateL.StateT () (Select.SelectT () Identity) ()),
    (StateS.StateT () (Select.SelectT () Identity) ()),
    (WriterL.WriterT String (Select.SelectT () Identity) ()),
    (WriterS.WriterT String (Select.SelectT () Identity) ()),
    (WriterC.WriterT String (Select.SelectT () Identity) ())
  )
useSelect = (
    select (\_ -> ()), select (\_ -> ()), select (\_ -> ()), select (\_ -> ()),
    select (\_ -> ()), select (\_ -> ()), select (\_ -> ()), select (\_ -> ()),
    select (\_ -> ()), select (\_ -> ()), select (\_ -> ()), select (\_ -> ()),
    select (\_ -> ()), select (\_ -> ())
  )

checkLiftCallCC :: (Monad m) => Except.ExceptT String (Cont.ContT () m) Int -> Except.ExceptT String (Cont.ContT () m) Int
checkLiftCallCC m = liftCallCC Cont.callCC (\_ -> m)

main :: IO ()
main = print (case useRWSInsts of (a, _, _) -> a)
"#;
    let loaded = loaded_mtl_instances(&[("Main.hs", src)]);
    assert_eq!(
        loaded.len(),
        93,
        "expected all 93 GHC.Internal.Mtl modules, got {}",
        loaded.len()
    );
}

/// I1: transitive transformer imports resolve instances even when Main only imports the helper.
#[test]
fn adr0350_i1_transitive_import_loads_instance() {
    let helper = r#"module Helper (readAndInc) where
import Control.Monad.Reader (ReaderT, ask, runReaderT)
import Control.Monad.State.Strict (State, get, put, runState)

readAndInc :: Int -> Int -> Int
readAndInc r s =
  snd (runState (runReaderT (do { n <- ask; cur <- get; put (cur + n) }) r) s)
"#;
    let main = r#"module Main where
import Helper (readAndInc)
main :: IO ()
main = print (readAndInc 40 2)
"#;
    let modules = compile_program(&[
        SourceText::utf8("Main.hs", main),
        SourceText::utf8("Helper.hs", helper),
    ])
    .expect("compile");
    assert_e2e_wasm_and_native(&modules, "42\n");
}

/// I2: only the class/transformer pairs reachable from imports are loaded.
#[test]
fn adr0350_i2_unused_transformers_are_not_loaded() {
    let state_only = r#"module Main where
import Control.Monad.State.Strict
main :: IO ()
main = print (execState (modify' (+ 1) >> modify' (* 2)) (20 :: Int))
"#;
    assert_eq!(
        loaded_mtl_instances(&[("Main.hs", state_only)]),
        Vec::<String>::new()
    );

    let state_and_reader = r#"module Main where
import Control.Monad.State.Strict
import Control.Monad.Reader
main :: IO ()
main = print (runState (runReaderT (do { r <- ask; modify' (+ r) }) (2 :: Int)) (40 :: Int))
"#;
    // `Control.Monad.State.Class` itself imports both `Trans.State.Lazy` and `Trans.State.Strict`,
    // so combining `State.Strict` with `Reader` loads those two plus `State.Reader`.
    assert_eq!(
        loaded_mtl_instances(&[("Main.hs", state_and_reader)]),
        vec![
            "GHC.Internal.Mtl.Reader.State.Lazy",
            "GHC.Internal.Mtl.Reader.State.Strict",
            "GHC.Internal.Mtl.State.Reader",
        ]
    );
}

/// I3: manual strict StateT Identity specializations preserve evaluation order and exceptions.
#[test]
fn adr0350_i3_written_versions_match_the_definitions() {
    let src = r#"module Main where
import Control.Exception (ErrorCall, evaluate, try)
import Control.Monad.State.Strict

concreteModify :: State Int ()
concreteModify = modify' undefined >> put 1

polyModify :: MonadState Int m => m ()
polyModify = modify' undefined >> put 1

concreteThen :: State Int ()
concreteThen = undefined >> put 1

polyThen :: MonadState Int m => m ()
polyThen = undefined >> put 1

isErr :: State Int () -> IO Bool
isErr m = do
  r <- try (evaluate (execState m 0)) :: IO (Either ErrorCall Int)
  return (either (const True) (const False) r)

main :: IO ()
main = do
  a <- isErr concreteModify
  b <- isErr polyModify
  c <- isErr concreteThen
  d <- isErr polyThen
  print (a, b, c, d)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "(True,True,True,True)\n");
}
