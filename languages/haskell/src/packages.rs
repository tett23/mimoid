//! The `Paths_` modules that cabal makes for a package (ADR 0215).

use std::fmt::Write as _;

/// A package whose `Paths_` module the frontend makes (ADR 0215).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaskellPackage {
    /// The name in the `.cabal` file, with its hyphens.
    pub name: String,
    /// The numbers of the version: at least one, each below 10^9.
    pub version: Vec<u32>,
}

impl HaskellPackage {
    /// Reads `<name>=<version>`.
    ///
    /// # Errors
    /// If the name or the version has not the form that cabal reads.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (name, version) = text
            .split_once('=')
            .ok_or_else(|| format!("--package needs <name>=<version>, not '{text}'"))?;
        let numbers = version.split('.').map(|n| {
            let canonical = matches!(n.len(), 1..=9)
                && n.bytes().all(|b| b.is_ascii_digit())
                && (n == "0" || !n.starts_with('0'));
            n.parse().ok().filter(|_| canonical)
        });
        let package = Self {
            name: name.to_owned(),
            version: numbers.collect::<Option<_>>().ok_or_else(|| {
                format!("the version '{version}' of the package '{name}' is not numbers of 1 to 9 digits, joined by '.'")
            })?,
        };
        package.check()?;
        Ok(package)
    }

    fn check(&self) -> Result<(), String> {
        let name = &self.name;
        let is_part = |part: &str| {
            part.bytes().all(|b| b.is_ascii_alphanumeric())
                && part.bytes().any(|b| b.is_ascii_alphabetic())
        };
        if !name.split('-').all(is_part) {
            return Err(format!(
                "'{name}' is not the name of a package: letters and digits, joined by '-', with a letter in each part"
            ));
        }
        if self.version.is_empty() || self.version.iter().any(|n| *n >= 1_000_000_000) {
            return Err(format!(
                "the version of the package '{name}' needs at least one number, each below 10^9"
            ));
        }
        Ok(())
    }

    /// The name as it is in the module and in the environment variables.
    fn id(&self) -> String {
        self.name.replace('-', "_")
    }
}

/// Checks the packages of a caller.
pub(crate) fn check_packages(packages: &[HaskellPackage]) -> Result<(), String> {
    for (i, package) in packages.iter().enumerate() {
        package.check()?;
        if packages[..i].iter().any(|p| p.name == package.name) {
            return Err(format!("the package '{}' is given twice", package.name));
        }
    }
    Ok(())
}

/// The source of the module `module`, if it is that of one of the packages.
pub(crate) fn paths_module(packages: &[HaskellPackage], module: &str) -> Option<String> {
    let id = module.strip_prefix("Paths_")?;
    let package = packages.iter().find(|p| p.id() == id)?;
    let numbers: Vec<String> = package.version.iter().map(u32::to_string).collect();
    let mut source = format!(
        "module {module}
  ( version
  , getBinDir, getLibDir, getDynLibDir, getDataDir, getLibexecDir
  , getDataFileName, getSysconfDir
  ) where

import Data.Version (Version (..))
import System.Environment (getEnv)
import Prelude

version :: Version
version = Version [{}] []

getBinDir, getLibDir, getDynLibDir, getDataDir, getLibexecDir, getSysconfDir :: IO FilePath
",
        numbers.join(",")
    );
    for (function, variable) in [
        ("getBinDir", "bindir"),
        ("getLibDir", "libdir"),
        ("getDynLibDir", "dynlibdir"),
        ("getDataDir", "datadir"),
        ("getLibexecDir", "libexecdir"),
        ("getSysconfDir", "sysconfdir"),
    ] {
        let _ = writeln!(source, "{function} = getEnv \"{id}_{variable}\"");
    }
    source.push_str(PATHS_FUNCTIONS);
    Some(source)
}

const PATHS_FUNCTIONS: &str = r#"
getDataFileName :: FilePath -> IO FilePath
getDataFileName name = do
  dir <- getDataDir
  pure (dir `joinFileName` name)

joinFileName :: String -> String -> FilePath
joinFileName "" fname = fname
joinFileName "." fname = fname
joinFileName dir "" = dir
joinFileName dir fname
  | last dir == '/' = dir ++ fname
  | otherwise = dir ++ '/' : fname
"#;

/// The error for a module that no one has, with how to get a `Paths_` module.
pub(crate) fn unknown_module(module: &str) -> String {
    let mut error = format!("unknown module '{module}'");
    if module.starts_with("Paths_") {
        error.push_str(
            "\nnote: cabal generates this module; pass --package <name>=<version> (ADR 0215)",
        );
    }
    error
}
