//! `GHC.IO.Exception`, GHC 9.10.3 `IOError` record fields, and `Foreign.C.Error.ePIPE`.
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::process::Command;

#[test]
fn ghc_io_exception_record_fields_and_ioexception() {
    let source = r#"module Main where
import Control.Exception (try)
import Foreign.C.Types (CInt)
import GHC.IO.Exception (IOErrorType (..), IOException (..), ioError, ioException, userError)

main :: IO ()
main = do
  let e = IOError Nothing ResourceVanished "loc" "desc" (Just (32 :: CInt)) (Just "f")
  print (ioe_type e == ResourceVanished, ioe_location e, ioe_description e, ioe_errno e, ioe_filename e)
  print (e == e, e == userError "desc")
  r1 <- try (ioError (userError "u")) :: IO (Either IOException ())
  r2 <- try (ioException (IOError Nothing DoesNotExistError "open" "missing" Nothing (Just "a"))) :: IO (Either IOException ())
  putStrLn (either show (const "ok") r1)
  putStrLn (either show (const "ok") r2)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(
        &modules,
        "(True,\"loc\",\"desc\",Just 32,Just \"f\")\n(True,False)\nuser error (u)\na: open: does not exist (missing)\n",
    );
}

#[cfg(feature = "peghs")]
#[test]
fn ghc_io_exception_matches_turtle_ignore_sigpipe() {
    let source = r#"module Main where
import Control.Exception (handle, throwIO)
import Foreign.C.Error (Errno (..), ePIPE, errnoToIOError)
import GHC.IO.Exception (IOErrorType (..), IOException (..))

ignoreSIGPIPE :: IO () -> IO ()
ignoreSIGPIPE = handle (\e -> case e of
    IOError
        { ioe_type = ResourceVanished
        , ioe_errno = Just ioe }
        | Errno ioe == ePIPE -> return ()
    _ -> throwIO e
    )

main :: IO ()
main = do
  let Errno pipeCode = ePIPE
  let sigpipe = IOError Nothing ResourceVanished "write" "broken pipe" (Just pipeCode) Nothing
  ignoreSIGPIPE (throwIO sigpipe)
  let err = errnoToIOError "open" ePIPE "broken pipe" Nothing
  print (ioe_errno err == Just pipeCode)
  putStrLn "ok"
"#;
    let dir = std::env::temp_dir().join(format!("mimoid_ghc_io_exception_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let hs = dir.join("Main.hs");
    let exe = dir.join("app");
    std::fs::write(&hs, source).expect("write");
    let built = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args([hs.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("build");
    assert!(
        built.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new(&exe).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "True\nok\n");
    assert_eq!(String::from_utf8_lossy(&run.stderr), "");
}
