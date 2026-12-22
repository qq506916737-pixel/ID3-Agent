#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod adjudicate;
mod audio;
mod desktop;
mod enrich;
mod matching;
mod providers;
mod research;
mod semantic;
mod shazam;
mod spotify;
mod websearch;
#[cfg(test)]
mod tests;
fn main() {
    desktop::run();
}
