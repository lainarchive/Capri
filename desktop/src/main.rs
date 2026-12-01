// Inherited from omher's code style; it never ran clippy.
#![allow(clippy::result_large_err, clippy::too_many_arguments, clippy::type_complexity, clippy::neg_cmp_op_on_partial_ord)]

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    // a TERMINALS Claude Code's status line runs this binary as a relay: handled before anything of the app starts
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // a restored Shell row's program (Program Resume): started in place of this process, before anything of the app
    if let Some(code) = relay_desktop::resume_exec(&args) {
        std::process::exit(code);
    }
    // Restart to update's keeper of the TERMINALS programs (rule 69): handled before anything of the app starts
    if let Some(code) = relay_desktop::terminal_keeper(&args) {
        std::process::exit(code);
    }
    if let Some(code) = relay_desktop::statusline_relay(&args) {
        std::process::exit(code);
    }
    // its hooks run this binary as a relay too (rule 66): handled before anything of the app starts
    if let Some(code) = relay_desktop::claude_hook_relay(&args) {
        std::process::exit(code);
    }
    relay_desktop::run()
}
