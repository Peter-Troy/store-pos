// Light or dark, chosen per PC.
//
// Where the choice lives: the PC's own database (app_settings key "theme"),
// which is NOT synced — each PC has its own look. A copy is kept in the
// browser storage of the app window so index.html can apply it before the
// first screen is drawn, with no wait for the engine.
//
// "match" follows the PC's Windows setting and changes with it, without a
// restart.

export type ThemeChoice = "light" | "dark" | "match";

const KEY = "storepos.theme";
const DARK_QUERY = "(prefers-color-scheme: dark)";

export function isThemeChoice(v: unknown): v is ThemeChoice {
  return v === "light" || v === "dark" || v === "match";
}

/** What the saved copy says, for the moment before the engine answers. */
export function savedChoice(): ThemeChoice {
  try {
    const v = localStorage.getItem(KEY);
    if (isThemeChoice(v)) return v;
  } catch {
    // Storage blocked: fall back to the default.
  }
  return "light";
}

function resolve(choice: ThemeChoice): "light" | "dark" {
  if (choice === "match") {
    return window.matchMedia?.(DARK_QUERY).matches ? "dark" : "light";
  }
  return choice;
}

/**
 * Show this look now, and remember it for the next start.
 *
 * Returns a function that stops watching Windows' own setting. Call it when
 * the choice changes, so only one watcher is ever running.
 */
export function applyTheme(choice: ThemeChoice): () => void {
  document.documentElement.setAttribute("data-theme", resolve(choice));
  try {
    localStorage.setItem(KEY, choice);
  } catch {
    // Storage blocked: the look still applies, it just is not remembered here.
  }

  if (choice !== "match" || !window.matchMedia) return () => {};
  const watcher = window.matchMedia(DARK_QUERY);
  const onChange = () => document.documentElement.setAttribute("data-theme", resolve("match"));
  watcher.addEventListener("change", onChange);
  return () => watcher.removeEventListener("change", onChange);
}
