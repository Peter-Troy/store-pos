// Item pictures: showing them, and preparing a new one.
//
// Pictures live in this PC's database (so they work offline and are part of
// every backup). The item list only carries each picture's version number;
// the picture itself is fetched once, kept in memory, and fetched again only
// when its version changes (for example after another PC replaced it).

import { useEffect, useRef, useState } from "react";
import { getItemImage } from "../api";
import { deviceWord } from "../platform";

// ---- In-memory cache ----------------------------------------------------------

const cache = new Map<string, { version: number; url: string }>();
const loading = new Map<string, Promise<string | null>>();

function load(id: string, version: number): Promise<string | null> {
  const key = `${id}@${version}`;
  let p = loading.get(key);
  if (!p) {
    p = getItemImage(id)
      .then((img) => {
        if (!img) return null;
        const url = `data:${img.mime};base64,${img.data_base64}`;
        cache.set(id, { version: img.version, url });
        return url;
      })
      .catch(() => null)
      .finally(() => loading.delete(key));
    loading.set(key, p);
  }
  return p;
}

/** The picture for an item as something an <img> can show, or null. */
export function useItemImage(id: string, version: number | null): string | null {
  const hit = version !== null ? cache.get(id) : undefined;
  const ready = hit && hit.version === version ? hit.url : null;
  const [url, setUrl] = useState<string | null>(ready);

  useEffect(() => {
    if (version === null) {
      setUrl(null);
      return;
    }
    const cached = cache.get(id);
    if (cached && cached.version === version) {
      setUrl(cached.url);
      return;
    }
    let alive = true;
    load(id, version).then((u) => alive && setUrl(u));
    return () => {
      alive = false;
    };
  }, [id, version]);

  return url;
}

// ---- Display --------------------------------------------------------------------

/** "Lucky Me Pancit Canton" → "LM". Shown when an item has no picture. */
function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const letters = words.slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "");
  return letters.join("") || "?";
}

/**
 * An item's picture, or a quiet tile with its initials when it has none.
 * `className` sets the size and shape (see .item-pic-* in styles.css).
 */
export function ItemPicture(props: { id: string; name: string; version: number | null; className?: string }) {
  // Only fetch a picture once its tile is on (or near) the screen, so a store
  // with hundreds of items does not load every picture the moment the till opens.
  const holder = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(() => cache.has(props.id));
  useEffect(() => {
    if (near || !holder.current) return;
    const watcher = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setNear(true);
      },
      { rootMargin: "300px" }
    );
    watcher.observe(holder.current);
    return () => watcher.disconnect();
  }, [near]);

  const url = useItemImage(props.id, near ? props.version : null);
  const cls = "item-pic " + (props.className ?? "");
  if (url) {
    return <img className={cls} src={url} alt="" draggable={false} />;
  }
  return (
    <span ref={holder} className={cls + " item-pic-empty"} aria-hidden="true">
      {initials(props.name)}
    </span>
  );
}

// ---- Preparing a new picture ----------------------------------------------------

const SIDE = 320; // pixels; shown at about 150, so this stays sharp on any screen

export interface PreparedImage {
  mime: string;
  dataBase64: string;
  /** For showing a preview before saving. */
  url: string;
}

/**
 * Shrink a photo to a small square before it is saved. The whole product is
 * kept visible (nothing is cropped off); any empty space is filled with white.
 * A phone photo of several megabytes becomes roughly 20 KB.
 */
export async function prepareImage(file: File): Promise<PreparedImage> {
  if (!file.type.startsWith("image/")) {
    throw new Error("Please choose a picture file (JPG or PNG).");
  }
  let bitmap: ImageBitmap;
  try {
    bitmap = await createImageBitmap(file);
  } catch {
    throw new Error("That file could not be opened as a picture.");
  }

  const canvas = document.createElement("canvas");
  canvas.width = SIDE;
  canvas.height = SIDE;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error(`This ${deviceWord()} could not prepare the picture.`);

  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, SIDE, SIDE);
  const scale = Math.min(SIDE / bitmap.width, SIDE / bitmap.height);
  const w = Math.round(bitmap.width * scale);
  const h = Math.round(bitmap.height * scale);
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(bitmap, Math.round((SIDE - w) / 2), Math.round((SIDE - h) / 2), w, h);
  bitmap.close();

  // Step the quality down until it is comfortably small.
  let url = "";
  for (const quality of [0.82, 0.7, 0.55, 0.4]) {
    url = canvas.toDataURL("image/jpeg", quality);
    if (url.length < 80_000) break;
  }
  return { mime: "image/jpeg", dataBase64: url.slice(url.indexOf(",") + 1), url };
}
