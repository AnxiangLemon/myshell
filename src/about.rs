//! Project details come from the same manifest as --version and the PE resource.
pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub const PLATFORM: &str = if cfg!(target_arch = "x86_64") {
    "Windows x64"
} else if cfg!(target_arch = "aarch64") {
    "Windows ARM64"
} else {
    "Windows x86"
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectLink {
    Repository,
    Guide,
    Issues,
    License,
}

impl ProjectLink {
    pub const ALL: [Self; 4] = [Self::Repository, Self::Guide, Self::Issues, Self::License];

    pub fn url(self) -> &'static str {
        match self {
            Self::Repository => REPOSITORY,
            Self::Guide => concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/README.md"),
            Self::Issues => concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"),
            Self::License => concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/LICENSE-AGPL"),
        }
    }
}

// Only include details shown in About. No paths, tab names or terminal output.
pub fn version_info(rendering: &str) -> String {
    format!("MyShell {VERSION} · {PLATFORM} · {rendering}")
}
