//! Creator / version information, shown in the UI, by `--about`, and kept in
//! the binary so anyone with a copy can see who made it.

pub const APP_NAME: &str = "PCB Inspector";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CREATOR: &str = "abyshergill";
pub const CREATOR_URL: &str = "https://github.com/abyshergill";

pub fn text() -> String {
    format!(
        "{APP_NAME} {VERSION}\nCreated by {CREATOR}\n{CREATOR_URL}\nAutomated Visual Inspection Platform"
    )
}
