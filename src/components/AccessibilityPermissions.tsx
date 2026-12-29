import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { type } from "@tauri-apps/plugin-os";
import { Keyboard } from "lucide-react";
import {
  checkAccessibilityPermission,
  requestAccessibilityPermission,
} from "tauri-plugin-macos-permissions-api";
import { Button } from "./ui/Button";

/** macOS only: without the accessibility permission nothing can be typed into
 * other apps, so every page says so until it is given. */
const AccessibilityPermissions: React.FC = () => {
  const { t } = useTranslation();
  const [missing, setMissing] = useState(false);
  const isMacOS = type() === "macos";

  const check = useCallback(async () => {
    try {
      setMissing(!(await checkAccessibilityPermission()));
    } catch (error) {
      console.warn("Failed to check the accessibility permission:", error);
    }
  }, []);

  // Again whenever the user comes back, most likely from System Settings.
  useEffect(() => {
    if (!isMacOS) return;
    void check();
    const recheck = () => void check();
    window.addEventListener("focus", recheck);
    return () => window.removeEventListener("focus", recheck);
  }, [isMacOS, check]);

  if (!missing) return null;

  const request = async () => {
    try {
      await requestAccessibilityPermission();
    } catch (error) {
      console.error("Failed to request the accessibility permission:", error);
    }
    await check();
  };

  return (
    <div
      role="alert"
      className="card flex w-full max-w-3xl items-center gap-3 px-4 py-3"
    >
      <span className="grid h-9 w-9 shrink-0 place-items-center rounded-lg bg-brand-soft text-brand-text">
        <Keyboard width={17} height={17} aria-hidden />
      </span>
      <p className="min-w-0 flex-1 text-[13px]">
        {t("accessibility.permissionsDescription")}
      </p>
      <Button onClick={() => void request()}>
        {t("accessibility.openSettings")}
      </Button>
    </div>
  );
};

export default AccessibilityPermissions;
