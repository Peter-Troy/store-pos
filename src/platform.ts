// Which kind of device the app is running on (Step 7).
//
// index.html marks the page with data-platform="tablet" on Android before the
// first paint; the visual harness does the same with &tablet=1. Everything
// here reads that one mark, so the screens and the stylesheet always agree.
// On Windows there is no mark and every answer is the PC one, exactly as
// before Step 7.

/** True on the Android tablet (touch layout, "this tablet" wording). */
export function isTablet(): boolean {
  return document.documentElement.getAttribute("data-platform") === "tablet";
}

/** "PC" on Windows, "tablet" on Android: for wording about THIS device, such as
 *  "Set up this PC". Wording about the store's other machines ("other PCs")
 *  is left as it is for now, so the Windows screens read exactly as before. */
export function deviceWord(): "PC" | "tablet" {
  return isTablet() ? "tablet" : "PC";
}
