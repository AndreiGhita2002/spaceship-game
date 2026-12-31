//! Opens the floorplan editor, which is a program or web page of its own.

/// In a new tab. The site has the editor in a folder next to the game.
#[cfg(target_arch = "wasm32")]
pub fn open() -> Result<(), String> {
    let window = web_sys::window().ok_or("There is no window")?;
    // egui handles clicks a frame later, which is soon enough for browsers to allow a new tab.
    // With `noopener` they never say whether it worked.
    window
        .open_with_url_and_target_and_features("editor/", "_blank", "noopener")
        .map_err(|_| "The browser didn't open the editor")?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub use desktop::open;

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use std::{
        io,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
    };

    /// As a process of its own, which goes on when the game ends.
    pub fn open() -> Result<(), String> {
        let game = std::env::current_exe().map_err(|e| format!("Can't find the editor: {e}"))?;
        let program = next_to(&game).ok_or(
            "The editor isn't in the folder of the game.\nFrom source: cargo build -p editor",
        )?;
        let mut editor = start(&program).map_err(|e| format!("Can't start the editor: {e}"))?;
        // Unix keeps processes that ended until someone asks how.
        std::thread::spawn(move || editor.wait());
        Ok(())
    }

    /// The program of the editor in the same folder as that of the game, if it is there.
    fn next_to(game: &Path) -> Option<PathBuf> {
        let editor = game.with_file_name(format!("editor{}", std::env::consts::EXE_SUFFIX));
        editor.is_file().then_some(editor)
    }

    fn start(program: &Path) -> io::Result<Child> {
        let mut command = Command::new(program);
        // The terminal of the game may close before the editor does.
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // So that Ctrl+C in that terminal only ends the game.
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.spawn()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_editor_is_found_next_to_the_game() {
            let folder = std::env::temp_dir().join(format!("open-editor-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let game = folder.join("spaceship");
            assert_eq!(next_to(&game), None);

            let editor = folder.join(format!("editor{}", std::env::consts::EXE_SUFFIX));
            std::fs::write(&editor, "").unwrap();
            let found = next_to(&game);
            std::fs::remove_dir_all(&folder).unwrap();
            assert_eq!(found, Some(editor));
        }

        /// Opens a window for a moment. Needs `cargo build -p editor`.
        #[test]
        #[ignore]
        fn the_editor_starts_and_stays_open() {
            // Tests are somewhere below the folder of the programs.
            let test = std::env::current_exe().unwrap();
            let program = test.ancestors().find_map(next_to).expect("the editor is built");
            let mut editor = start(&program).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(3));
            let ended = editor.try_wait().unwrap();
            let _ = editor.kill();
            editor.wait().unwrap();
            assert_eq!(ended, None);
        }
    }
}
