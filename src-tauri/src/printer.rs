// Windows printing, two small jobs:
//   1. list_printers(): the names Windows knows, for the Settings screen.
//   2. print_raw(): push ESC/POS bytes straight to a printer ("RAW" mode),
//      bypassing drivers and dialogs — the fast path thermal printers expect.
//
// Raw printing uses the winspool API via Microsoft's official `windows`
// crate. The sequence is the standard one: open printer -> start document
// -> start page -> write bytes -> end page -> end document -> close.

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Graphics::Printing::{
        ClosePrinter, EndDocPrinter, EndPagePrinter, OpenPrinterW, StartDocPrinterW,
        StartPagePrinter, WritePrinter, DOC_INFO_1W,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// UTF-16, NUL-terminated buffer for Windows string APIs.
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn list_printers() -> Result<Vec<String>, String> {
        // PowerShell's Get-Printer is the most reliable way to enumerate
        // without pulling in more API surface; hidden window, no profile.
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-Printer | ForEach-Object Name",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Could not list printers: {e}"))?;
        if !out.status.success() {
            return Err("Could not list printers.".into());
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect())
    }

    pub fn print_raw(printer_name: &str, bytes: &[u8]) -> Result<(), String> {
        let name_w = wide(printer_name);
        let mut doc_name = wide("Store POS Receipt");
        let mut datatype = wide("RAW");

        unsafe {
            let mut handle = HANDLE::default();
            OpenPrinterW(PCWSTR(name_w.as_ptr()), &mut handle, None).map_err(|_| {
                format!("Could not open printer \"{printer_name}\". Is it connected and turned on?")
            })?;

            // Everything after open must close the handle, so run the body
            // and close before returning its result.
            let result = (|| -> Result<(), String> {
                let doc = DOC_INFO_1W {
                    pDocName: PWSTR(doc_name.as_mut_ptr()),
                    pOutputFile: PWSTR::null(),
                    pDatatype: PWSTR(datatype.as_mut_ptr()),
                };
                if StartDocPrinterW(handle, 1, &doc) == 0 {
                    return Err("The printer refused the print job.".into());
                }
                let page_result = (|| -> Result<(), String> {
                    if !StartPagePrinter(handle).as_bool() {
                        return Err("The printer could not start the page.".into());
                    }
                    let mut written: u32 = 0;
                    let ok = WritePrinter(
                        handle,
                        bytes.as_ptr() as *const core::ffi::c_void,
                        bytes.len() as u32,
                        &mut written,
                    )
                    .as_bool();
                    let _ = EndPagePrinter(handle);
                    if !ok || written as usize != bytes.len() {
                        return Err("The receipt did not fully reach the printer. Check paper and cable, then print again.".into());
                    }
                    Ok(())
                })();
                let _ = EndDocPrinter(handle);
                page_result
            })();

            let _ = ClosePrinter(handle);
            result
        }
    }
}

#[cfg(not(windows))]
mod imp {
    // Not Windows (the Android tablet, Step 7): no Windows printer list.
    // Network and Bluetooth printing for the tablet come in T7-09 / T7-10.
    // Until then the sale is still saved; only the paper receipt is missing.
    pub fn list_printers() -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    pub fn print_raw(_printer_name: &str, _bytes: &[u8]) -> Result<(), String> {
        // Also used by "Print test receipt", so it does not claim a sale exists.
        Err("Printing from the tablet is not ready yet, so nothing was printed. Sales are still saved as normal.".into())
    }
}

pub use imp::{list_printers, print_raw};
