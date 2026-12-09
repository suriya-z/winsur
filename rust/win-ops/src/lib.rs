//! Native Windows operational layer for Winsur:
//! - `hook`: zero-PowerShell stdin hook forwarder replacing `hooks/winsur-hook.ps1`
//! - `win32`: direct `EnumWindows` + `CreateToolhelp32Snapshot` window discovery/focus (zero `csc.exe`/WMI)
//! - `conpty`: Windows Pseudo Console (`CreatePseudoConsole`) broker eliminating `SendInput` hacks

pub mod conpty;
pub mod hook;
pub mod origin;
pub mod win32;
