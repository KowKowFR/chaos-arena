//! Rebuild the crate when a migration is added: `sqlx::migrate!` embeds the
//! `migrations/` directory at compile time.

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
