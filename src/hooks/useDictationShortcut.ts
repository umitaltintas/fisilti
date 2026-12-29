import { useSettingsStore } from "@/stores/settingsStore";
import { formatKeyCombination } from "@/lib/utils/keyboard";
import { useOsType } from "./useOsType";
import { usePortalShortcuts } from "./usePortalShortcuts";

/** The keys that start a dictation, ready to show; empty when none are set.
 * On Wayland the desktop decides which ones they are. */
export function useDictationShortcut(): string {
  const osType = useOsType();
  const portal = usePortalShortcuts();
  const binding = useSettingsStore(
    (s) => s.settings?.bindings.transcribe?.current_binding ?? "",
  );
  if (portal.active) return portal.triggers.transcribe ?? "";
  return formatKeyCombination(binding, osType);
}
