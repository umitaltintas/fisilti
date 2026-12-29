import type { TFunction } from "i18next";
import type { AudioDevice } from "@/bindings";

/** Devices for a dropdown. The backend calls "whatever the system uses"
 * `Default`; only its label is translated. */
export const deviceOptions = (devices: AudioDevice[], t: TFunction) =>
  devices.map(({ name }) => ({
    value: name,
    label: name === "Default" ? t("settings.sound.systemDefault") : name,
  }));
