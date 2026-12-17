// Settings → Updates. Admins only, like the rest of Settings.
//
// Store POS does not update itself (owner's decision, 2026-12-12). A new
// version is installed by hand on each PC: by USB stick, or by connecting with
// AnyDesk. This pane shows the version on this device and the steps, so
// whoever is at the PC (or connected to it) has them in front of them.
// The full guide is docs/release-checklist.md.

import { useEffect, useState } from "react";
import { appVersion, licenseStatus } from "../api";
import { LicenseStatus } from "../types";
import { deviceWord, isTablet } from "../platform";

export default function UpdatesPane() {
  const [version, setVersion] = useState<string | null>(null);
  useEffect(() => {
    appVersion().then(setVersion).catch(() => setVersion(""));
  }, []);
  const [license, setLicense] = useState<LicenseStatus | null>(null);
  useEffect(() => {
    licenseStatus().then(setLicense).catch(() => setLicense(null));
  }, []);
  const tablet = isTablet();

  return (
    <>
      <h3>Updates</h3>
      <p>
        This {deviceWord()} has Store POS version <strong>{version || "…"}</strong>.
      </p>
      {license?.required && license.unlocked && (
        <p>
          Unlocked on <strong>{license.unlocked_on}</strong> with license code no. {license.code_number}.
        </p>
      )}
      <p className="muted">
        Store POS does not update itself. Each new version is installed by hand on each {deviceWord()}, so nothing
        changes until you decide.
      </p>

      <h4>To install a new version on this {deviceWord()}</h4>
      {tablet ? (
        <ol className="update-steps">
          <li>Finish or hold the current sale.</li>
          <li>
            Copy the new app file (<span className="path-text">StorePOS-&lt;version&gt;.apk</span>) to this tablet and
            open it. Use only an app file from the owner's own release folder.
          </li>
          <li>
            Android asks whether to update the app: tap <strong>Update</strong> (on some tablets,{" "}
            <strong>Install</strong>), then <strong>Open</strong>. The first time, Android may ask to allow installing
            from that app: switch on <strong>Allow from this source</strong>, then go back.
          </li>
          <li>Check that this page shows the new version number.</li>
        </ol>
      ) : (
        <ol className="update-steps">
          <li>
            Copy the new installer (<span className="path-text">StorePOS-&lt;version&gt;-setup.exe</span>) to this PC,
            from a USB stick or through AnyDesk. Use only an installer from the owner's own release folder.
          </li>
          <li>Finish or hold the current sale, then close Store POS.</li>
          <li>
            Double-click the installer. If Windows warns about an unknown publisher, choose{" "}
            <strong>More info</strong>, then <strong>Run anyway</strong>.
          </li>
          <li>
            On the installer's last page, leave <strong>Run Store POS</strong> ticked and press{" "}
            <strong>Finish</strong> (or open it from the desktop shortcut). Check that this page shows the new number.
          </li>
        </ol>
      )}

      <p className="muted">
        {tablet
          ? "Do not uninstall the app first: on a tablet, uninstalling deletes its data. Installing over the top keeps your sales, staff, items and settings."
          : "There is no need to uninstall the old version first. Your sales, staff, items and settings stay as they are: they live in C:\\StorePOS, which installing never touches. A backup is made automatically if the new version changes how data is stored."}
      </p>
      <p className="muted">
        To see which {tablet ? "counters" : "PCs"} still need the new version, open <strong>Cloud sync</strong> and
        look at the <strong>App version</strong> column under {tablet ? "Counters" : "PCs"} in this store.
      </p>
    </>
  );
}
