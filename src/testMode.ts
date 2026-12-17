// Whether this run is the TEST shop (the app was started with --test).
//
// Set once at startup from the engine's setup_status, and read anywhere a
// screen needs to show the banner or a test-only button. The engine is what
// actually keeps the test shop away from the real data and the cloud; this is
// only so the screens can say so.

import { useSyncExternalStore } from "react";

let testMode = false;
/** The REAL shop opened a test shop's data file (copied over by hand). */
let strayTestData = false;
const listeners = new Set<() => void>();

export function setTestMode(on: boolean, stray = false) {
  if (on === testMode && stray === strayTestData) return;
  testMode = on;
  strayTestData = stray;
  // Lets the stylesheet make room for the banner on every screen.
  document.body.classList.toggle("test-mode", on || stray);
  listeners.forEach((l) => l());
}

export const isTestMode = () => testMode;

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};

export function useStrayTestData(): boolean {
  return useSyncExternalStore(subscribe, () => strayTestData);
}

export function useTestMode(): boolean {
  return useSyncExternalStore(subscribe, () => testMode);
}
