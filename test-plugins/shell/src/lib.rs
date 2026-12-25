//! `test.shell`: a shell that starts and then can't read its first View, as one that was built with an
//! earlier engine. The app's tests load it, and the app never bundles it.

use achart_sdk::Shell;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::Lengths;
use achart_sdk::panel::Handled;
use achart_sdk::shell::{Installed, ShellCommand, ShellInput, ShellViewed, WindowView};

/// The shell, which refuses every View.
#[derive(Debug)]
struct Old;

impl Shell for Old {
    fn installed(&mut self, _installed: Installed) -> Result<(), String> {
        Ok(())
    }

    fn view(
        &mut self,
        _view: &WindowView,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<ShellViewed, String> {
        Err("couldn't decode the request".into())
    }

    fn input(
        &mut self,
        _input: &ShellInput,
        _lengths: &Lengths,
        _measure: &dyn Measure,
    ) -> Result<Handled, String> {
        Ok(Handled::default())
    }

    fn command(&mut self, _command: &ShellCommand) -> Result<(), String> {
        Ok(())
    }

    fn save(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's shell functions return a Result"
)]
fn old(_state: Option<&[u8]>) -> Result<Old, String> {
    Ok(Old)
}

achart_sdk::shell_plugin!(old, id = "test.shell");
