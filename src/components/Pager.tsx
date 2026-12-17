// Paging for the long lists: items, activity, staff, recent sales.
//
// The lists are read from this PC's own database and are already in memory, so
// paging here is about what the screen draws, not about fetching less. Drawing
// a thousand rows at once makes the screen stutter on a counter PC, and nobody
// reads a thousand rows anyway.
//
// The pager hides itself when everything fits on one page, so a small shop
// never sees a control it does not need.

import { useEffect, useState } from "react";

/** How many rows a screen shows at once. Tuned to the row height of each list
 *  at 1366x768, the size of a counter screen. */
export const PER_PAGE = {
  /** Tall rows: picture, name, several figures and three buttons. */
  items: 25,
  /** Same table shape as items. */
  sales: 25,
  /** One dense line each, so more fit comfortably. */
  activity: 50,
  /** Most shops have a handful of staff and will never see the pager. */
  staff: 20,
  /** Cards on the till, six to a row. Searching and scanning are the usual
   *  way in, so this mostly exists to stop a big catalogue drawing at once. */
  tiles: 36,
  /** Short lists inside a dialog, where a long scroll is worse than a page. */
  dialog: 10,
  /** One line each: stock alerts, snapshot differences, table views. */
  lines: 25,
  /** The figures behind a chart. */
  rows: 50,
} as const;

interface Paged<T> {
  /** Just the rows for the page being shown. */
  rows: T[];
  page: number;
  pages: number;
  total: number;
  perPage: number;
  setPage: (n: number) => void;
}

/**
 * Cut a list into pages.
 *
 * `resetWhen` is anything that means "this is a different list now" — a search
 * box, a chosen filter. When it changes the pager goes back to page 1, because
 * staying on page 7 of a list that now has two pages would look like a bug.
 */
export function usePaged<T>(all: T[], perPage: number, resetWhen: unknown = null): Paged<T> {
  const [page, setPage] = useState(1);
  const pages = Math.max(1, Math.ceil(all.length / perPage));

  useEffect(() => setPage(1), [resetWhen]);
  // The list can shrink under us (an item archived, a filter applied), leaving
  // the chosen page past the end.
  useEffect(() => {
    setPage((p) => Math.min(p, Math.max(1, Math.ceil(all.length / perPage))));
  }, [all.length, perPage]);

  const safe = Math.min(page, pages);
  return {
    rows: all.slice((safe - 1) * perPage, safe * perPage),
    page: safe,
    pages,
    total: all.length,
    perPage,
    setPage,
  };
}

/** The control itself. Renders nothing at all when there is only one page. */
export function Pager<T>({ paged, what }: { paged: Paged<T>; what: string }) {
  const { page, pages, total, perPage, setPage } = paged;
  if (pages <= 1) return null;
  // Counted from the page size, not from total/pages: the last page is usually
  // short, so dividing would misreport where every later page starts.
  const from = (page - 1) * perPage + 1;
  const to = Math.min(total, from + paged.rows.length - 1);

  return (
    <nav className="pager" aria-label={`${what} pages`}>
      <span className="pager-count">
        {from}–{to} of {total} {what}
      </span>
      <button className="btn btn-small" onClick={() => setPage(page - 1)} disabled={page === 1}>
        Previous
      </button>
      <span className="pager-page">
        Page {page} of {pages}
      </span>
      <button className="btn btn-small" onClick={() => setPage(page + 1)} disabled={page === pages}>
        Next
      </button>
    </nav>
  );
}
