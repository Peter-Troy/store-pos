// Barcode scanner support. USB/Bluetooth scanner guns act as a very fast
// keyboard: they "type" the code and press Enter in well under a second.
// This hook watches all keystrokes; a rapid burst ending in Enter is a scan,
// while human typing (slower) is left alone for the search box.

import { useEffect, useRef } from "react";

const MAX_KEY_GAP_MS = 60; // scanners type faster than this between keys
const MIN_CODE_LENGTH = 4;

export function useBarcodeScanner(onScan: (code: string) => void) {
  const buffer = useRef<string>("");
  const lastKeyAt = useRef<number>(0);
  const handler = useRef(onScan);
  handler.current = onScan;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const now = Date.now();
      // Too slow since the last key = a human; start the buffer over.
      if (now - lastKeyAt.current > MAX_KEY_GAP_MS) buffer.current = "";
      lastKeyAt.current = now;

      if (e.key === "Enter") {
        if (buffer.current.length >= MIN_CODE_LENGTH) {
          e.preventDefault();
          e.stopPropagation();
          const code = buffer.current;
          buffer.current = "";
          handler.current(code);
        }
        return;
      }
      if (e.key.length === 1) buffer.current += e.key;
    };
    // Capture phase so a scan is caught even while an input has focus.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
}
