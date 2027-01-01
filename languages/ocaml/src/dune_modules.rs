//! Module ownership in an already resolved Dune graph (root ADR 0372).

use crate::lower::{self, FRONTEND};
use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, with_source_path};
use mimoid_lang_common::names::{
    ExportedName, ModuleEntry, ModuleInterface, ModulePath, NameEnv, NameKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

type Unit = (String, String);

#[derive(Debug)]
pub struct DuneModules {
    units: BTreeMap<Unit, PathBuf>,
    exports: BTreeMap<String, Unit>,
    locals: BTreeMap<Unit, Unit>,
    dependencies: BTreeMap<Unit, BTreeSet<Unit>>,
}

impl DuneModules {
    /// Read tab-separated records for one fixed closure:
    ///
    /// - `unit OWNER MODULE SOURCE`, with a closure-relative implementation path
    /// - `export PUBLIC.PATH OWNER MODULE`, visible within the selected closure
    /// - `local OWNER ALIAS MODULE`, visible only to sources owned by OWNER
    /// - `depends OWNER MODULE TARGET_OWNER TARGET_MODULE`, a file initialization edge
    ///
    /// The graph producer supplies the complete unit set, public export map and initialization
    /// edges. This reader does not evaluate Dune files.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut units = BTreeMap::new();
        let mut exports = BTreeMap::new();
        let mut locals = BTreeMap::new();
        let mut paths = BTreeSet::new();
        let mut dependencies = BTreeMap::<Unit, BTreeSet<Unit>>::new();
        for (line, row) in text.lines().enumerate() {
            let parts: Vec<_> = row.split('\t').collect();
            let unit = |owner: &str, name: &str| (owner.to_owned(), name.to_owned());
            let error = |message: &str| format!("Dune module map line {}: {message}", line + 1);
            if parts.iter().any(|part| part.is_empty()) {
                return Err(error("empty graph field"));
            }
            match parts.as_slice() {
                ["unit", owner, name, source] => {
                    let path = PathBuf::from(source);
                    if !module_component(name)
                        || path.extension().is_none_or(|ext| ext != "ml")
                        || !path.components().all(|p| matches!(p, Component::Normal(_)))
                    {
                        return Err(error("invalid module name or source path"));
                    }
                    if !paths.insert(path.clone())
                        || units.insert(unit(owner, name), path).is_some()
                    {
                        return Err(error(&format!(
                            "duplicate Dune unit {owner}.{name} ({source})"
                        )));
                    }
                }
                ["export", public, owner, name] => {
                    if !public.split('.').all(module_component) {
                        return Err(error("invalid public module path"));
                    }
                    if exports
                        .insert((*public).to_owned(), unit(owner, name))
                        .is_some()
                    {
                        return Err(error(&format!("duplicate public module path {public}")));
                    }
                }
                ["local", owner, alias, name] => {
                    if !module_component(alias) {
                        return Err(error("invalid local module alias"));
                    }
                    if locals
                        .insert(unit(owner, alias), unit(owner, name))
                        .is_some()
                    {
                        return Err(error(&format!("duplicate module alias {owner}.{alias}")));
                    }
                }
                ["depends", owner, name, target_owner, target_name] => {
                    dependencies
                        .entry(unit(owner, name))
                        .or_default()
                        .insert(unit(target_owner, target_name));
                }
                _ => return Err(error("invalid graph record")),
            }
        }
        for (owner, name) in exports
            .values()
            .chain(locals.values())
            .chain(dependencies.keys())
            .chain(dependencies.values().flatten())
        {
            if !units.contains_key(&(owner.clone(), name.clone())) {
                return Err(format!("Dune module map has no unit {owner}.{name}"));
            }
        }
        for path in exports.keys() {
            if let Some((offset, _)) = path
                .match_indices('.')
                .find(|(offset, _)| exports.contains_key(&path[..*offset]))
            {
                return Err(format!(
                    "Dune module map gives {} both a source unit and generated members",
                    &path[..offset]
                ));
            }
        }
        Ok(Self {
            units,
            exports,
            locals,
            dependencies,
        })
    }

    /// Resolve an exact module path as exposed to an owner or to a library client.
    #[must_use]
    pub fn resolve(&self, owner: Option<&str>, path: &str) -> Option<&Path> {
        let unit = owner
            .and_then(|owner| self.locals.get(&(owner.to_owned(), path.to_owned())))
            .or_else(|| self.exports.get(path))?;
        self.units.get(unit).map(PathBuf::as_path)
    }

    /// Compile one entry and the complete set of implementation units in this map. Source
    /// interfaces use the identity of their paired implementation.
    pub fn compile(
        &self,
        root: &Path,
        sources: &[SourceText],
        exports: &[String],
    ) -> Result<Vec<FrontendCoreModule>, String> {
        let by_source: BTreeMap<_, _> = self
            .units
            .iter()
            .map(|(unit, file)| (root.join(file), unit))
            .collect();
        let identities: BTreeMap<_, _> = self
            .units
            .keys()
            .enumerate()
            .map(|(i, unit)| (unit, ModulePath(vec![format!("@dune{i}")])))
            .collect();
        let mut seen = BTreeSet::new();
        let input_units: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(i, src)| {
                if src.path.extension().is_some_and(|ext| ext == "mli") {
                    return by_source
                        .get(&src.path.with_extension("ml"))
                        .copied()
                        .map(Some)
                        .ok_or_else(|| {
                            format!("Dune map has no implementation for {}", src.path.display())
                        });
                }
                if let Some(unit) = by_source.get(&src.path).copied() {
                    if !seen.insert(unit) {
                        return Err(format!("duplicate Dune source {}", src.path.display()));
                    }
                    return Ok(Some(unit));
                }
                if i == 0 {
                    return Ok(None);
                }
                Err(format!("Dune map has no unit for {}", src.path.display()))
            })
            .collect::<Result<_, _>>()?;
        if let Some((unit, file)) = self.units.iter().find(|(unit, _)| !seen.contains(unit)) {
            return Err(format!(
                "Dune input {}.{} missing: {}",
                unit.0,
                unit.1,
                file.display()
            ));
        }
        let aliases: Vec<BTreeMap<_, _>> = input_units
            .iter()
            .map(|unit| {
                let global = self
                    .exports
                    .iter()
                    .filter(|(path, _)| !path.contains('.'))
                    .map(|(alias, unit)| (alias.clone(), identities[unit].clone()));
                let local = self
                    .locals
                    .iter()
                    .filter(|((owner, _), _)| unit.is_some_and(|unit| unit.0 == *owner))
                    .map(|((_, alias), unit)| (alias.clone(), identities[unit].clone()));
                global.chain(local).collect()
            })
            .collect();

        let mut wrappers = BTreeMap::<ModulePath, Vec<ExportedName>>::new();
        for (public, unit) in &self.exports {
            let path = ModulePath::from_dotted(public);
            for end in 1..path.0.len() {
                let prefix = ModulePath(path.0[..end].to_vec());
                let member = path.0[end].clone();
                let target = if end + 1 == path.0.len() {
                    identities[unit].clone()
                } else {
                    prefix.child(&member)
                };
                let names = wrappers.entry(prefix).or_default();
                let alias = ExportedName {
                    name: member,
                    symbol: target.dotted(),
                    kind: NameKind::Module,
                    public: true,
                };
                if !names.contains(&alias) {
                    names.push(alias);
                }
            }
        }
        let contexts: Vec<_> = sources
            .iter()
            .zip(&input_units)
            .map(|(src, unit)| {
                let mut logical = src.clone();
                if let Some(unit) = unit {
                    let ext = src
                        .path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .unwrap_or("ml");
                    logical
                        .path
                        .set_file_name(format!("{}.{ext}", identities[unit].dotted()));
                }
                logical
            })
            .collect();
        let csts = sources
            .iter()
            .map(|src| (FRONTEND.parse)(src).map_err(|e| with_source_path(&src.path, &e)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut interfaces = Vec::new();
        for (i, ((src, cst), aliases)) in contexts.iter().zip(&csts).zip(&aliases).enumerate() {
            interfaces.push(
                lower::collect_with_aliases(&src.path, cst, i, aliases)
                    .map_err(|e| with_source_path(&sources[i].path, &e))?,
            );
        }
        interfaces.push(ModuleInterface {
            input_index: sources.len(),
            modules: wrappers
                .into_iter()
                .map(|(path, names)| ModuleEntry::new(path, names))
                .collect(),
        });
        let env = NameEnv::from_interfaces(&interfaces);
        let mut lowered = Vec::new();
        for (i, ((src, cst), aliases)) in contexts.iter().zip(&csts).zip(aliases).enumerate() {
            let uses = input_units[i]
                .and_then(|unit| self.dependencies.get(unit))
                .into_iter()
                .flatten()
                .map(|unit| identities[unit].dotted())
                .collect();
            let original = &sources[i].path;
            let lowered_source =
                lower::compile_with_aliases(src, cst, i, &env, aliases, Some(uses)).map_err(
                    |error| {
                        with_source_path(
                            original,
                            &error.replace(
                                &src.path.to_string_lossy().into_owned(),
                                &original.to_string_lossy(),
                            ),
                        )
                    },
                )?;
            lowered.push(lowered_source);
        }
        let mut modules = lower::compile_library(&contexts, &csts, &env, lowered)?;
        crate::files::export_functions(&contexts, &mut modules, exports)?;
        Ok(modules)
    }
}

fn module_component(part: &str) -> bool {
    let mut chars = part.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'')
}
