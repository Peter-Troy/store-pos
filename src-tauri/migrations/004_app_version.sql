-- Step 5: which version of Store POS each PC is running.
--
-- Each PC writes its own version here at startup; sync carries it to the
-- other PCs, so Settings → PCs in this store can show every PC's version
-- (useful when rolling out an update to the pilot PC first).

ALTER TABLE devices ADD COLUMN app_version TEXT;
