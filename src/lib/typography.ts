// Imported first by every window: the typeface, and the platform attribute
// that fonts.css and App.css key off.
import { platform } from "@tauri-apps/plugin-os";
import "../fonts.css";

document.documentElement.dataset.platform = platform();
