//! The loader's launcher, a Windows program; on any other system it does nothing.

#[cfg(windows)]
mod launcher;

fn main() {
    #[cfg(windows)]
    launcher::main();
}
