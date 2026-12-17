pub mod elf_link;
pub mod gc;
pub mod icf;
pub mod input;
pub mod macho_link;
pub mod symtab;

use std::fmt;

use super::NativeObject;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTargetFormat {
    Elf64Aarch64,
    Elf64X86_64,
    MachoArm64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutputKind {
    StaticExecutable,
    DynamicExecutable,
    SharedLibrary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IcfMode {
    #[default]
    None,
    Safe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkConfig {
    pub format: LinkTargetFormat,
    pub output_kind: LinkOutputKind,
    pub entry_symbol: String,
    pub gc_sections: bool,
    pub icf: IcfMode,
    pub library_paths: Vec<String>,
    pub libraries: Vec<String>,
    pub syslibroot: Option<String>,
}

/// Linker options embedded in [`crate::CompileOptions`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeLinkOptions {
    pub link_inputs: Vec<String>,
    pub library_paths: Vec<String>,
    pub libraries: Vec<String>,
    pub gc_sections: bool,
    pub icf: IcfMode,
    pub syslibroot: Option<String>,
}

#[derive(Debug, Clone)]
pub enum LinkInput {
    InMemory(NativeObject),
    Bytes { name: String, data: Vec<u8> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkRelocKind {
    Aarch64Call26,
    Aarch64Jump26,
    Aarch64AdrPrelPgHi21,
    Aarch64AddAbsLo12Nc,
    Aarch64AdrGotPage,
    Aarch64Ld64GotLo12Nc,
    Aarch64Abs64,
    X86Plt32,
    X86Pc32,
    X86Gotpcrel,
    X86RexGotpcrelx,
    X86Abs64,
    MachoArm64Branch26,
    MachoArm64Page21,
    MachoArm64Pageoff12,
    MachoArm64GotLoadPage21,
    MachoArm64GotLoadPageoff12,
    MachoArm64PointerToGot,
    MachoArm64Unsigned64,
}

impl LinkRelocKind {
    /// Returns true if this relocation is a direct call or branch (safe for ICF).
    #[must_use]
    pub const fn is_call_or_branch(self) -> bool {
        matches!(
            self,
            Self::Aarch64Call26 | Self::Aarch64Jump26 | Self::X86Plt32 | Self::MachoArm64Branch26
        )
    }

    /// Returns true if this relocation references a GOT slot.
    #[must_use]
    pub const fn needs_got(self) -> bool {
        matches!(
            self,
            Self::Aarch64AdrGotPage
                | Self::Aarch64Ld64GotLo12Nc
                | Self::X86Gotpcrel
                | Self::X86RexGotpcrelx
                | Self::MachoArm64GotLoadPage21
                | Self::MachoArm64GotLoadPageoff12
                | Self::MachoArm64PointerToGot
        )
    }
}

#[derive(Debug, Clone)]
pub struct LinkSection {
    pub id: usize,
    pub unit_id: usize,
    pub name: String,
    pub segment: String,
    pub align: u64,
    pub flags: u64,
    pub data: Vec<u8>,
    pub relocs: Vec<LinkReloc>,
    pub is_alloc: bool,
    pub is_exec: bool,
    pub is_write: bool,
    pub keep: bool,
    pub alive: bool,
    pub folded_into: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct LinkReloc {
    pub offset: u64,
    pub kind: LinkRelocKind,
    pub symbol_id: usize,
    pub addend: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkError {
    pub message: String,
}

impl LinkError {
    #[must_use]
    pub fn new(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
        }
    }
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LinkError {}

#[derive(Debug, Clone)]
pub struct LinkArtifact {
    pub bytes: Vec<u8>,
    pub sections_total: usize,
    pub sections_kept: usize,
    pub icf_folded: usize,
    pub archive_members_loaded: Vec<String>,
}

/// Links the given inputs according to `config`, returning the raw output binary.
pub fn link(inputs: &[LinkInput], config: &LinkConfig) -> Result<Vec<u8>, LinkError> {
    link_with_stats(inputs, config).map(|a| a.bytes)
}

/// Links the given inputs according to `config`, returning the binary and link statistics.
pub fn link_with_stats(
    inputs: &[LinkInput],
    config: &LinkConfig,
) -> Result<LinkArtifact, LinkError> {
    if inputs.is_empty() {
        return Err(LinkError::new("linker error: no input files"));
    }

    let parsed = input::parse_inputs(inputs, config)?;
    let mut state = symtab::resolve_symbols(parsed, config)?;

    let sections_total = state.sections.iter().filter(|s| s.is_alloc).count();

    if config.gc_sections {
        gc::mark_reachable_sections(&mut state, config);
    } else {
        for sec in &mut state.sections {
            sec.alive = true;
        }
    }

    let icf_folded = if config.icf == IcfMode::Safe {
        icf::fold_identical_sections(&mut state, config)
    } else {
        0
    };

    let sections_kept = state
        .sections
        .iter()
        .filter(|s| s.is_alloc && s.alive && s.folded_into.is_none())
        .count();

    let bytes = match config.format {
        LinkTargetFormat::Elf64Aarch64 | LinkTargetFormat::Elf64X86_64 => {
            elf_link::emit_elf(&state, config)?
        }
        LinkTargetFormat::MachoArm64 => macho_link::emit_macho(&state, config)?,
    };

    Ok(LinkArtifact {
        bytes,
        sections_total,
        sections_kept,
        icf_folded,
        archive_members_loaded: state.archive_members_loaded,
    })
}
