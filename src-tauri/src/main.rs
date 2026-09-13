// No console window for an installed release build on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cube_nirs_lib::run();
}
