import { useEffect, useState, useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { platform } from "@tauri-apps/plugin-os";
import {
  checkAccessibilityPermission,
  requestAccessibilityPermission,
  checkMicrophonePermission,
  requestMicrophonePermission,
} from "tauri-plugin-macos-permissions-api";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";
import { Button } from "../ui/Button";
import { OnboardingFrame } from "./OnboardingFrame";
import { Check, Keyboard, Loader2, Mic, type LucideIcon } from "lucide-react";

interface AccessibilityOnboardingProps {
  onComplete: () => void;
  /** Nothing follows: the app is set up, only a permission is missing. */
  onlyStep?: boolean;
}

type PermissionStatus = "checking" | "needed" | "waiting" | "granted";
type PermissionPlatform = "macos" | "windows" | "other";

interface PermissionsState {
  accessibility: PermissionStatus;
  microphone: PermissionStatus;
}

const AccessibilityOnboarding: React.FC<AccessibilityOnboardingProps> = ({
  onComplete,
  onlyStep = false,
}) => {
  const { t } = useTranslation();
  const refreshAudioDevices = useSettingsStore(
    (state) => state.refreshAudioDevices,
  );
  const refreshOutputDevices = useSettingsStore(
    (state) => state.refreshOutputDevices,
  );
  const [permissionPlatform, setPermissionPlatform] =
    useState<PermissionPlatform | null>(null);
  const [permissions, setPermissions] = useState<PermissionsState>({
    accessibility: "checking",
    microphone: "checking",
  });
  const pollingRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const timeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const errorCountRef = useRef<number>(0);
  // The initial permission check (and its side effects: initializing input
  // handling, completing onboarding) must run once, however often the parent
  // re-renders or hands us a new callback.
  const initialCheckStartedRef = useRef(false);
  const accessibilityInitializedRef = useRef(false);
  const completedRef = useRef(false);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;
  const MAX_POLLING_ERRORS = 3;

  const isMacOS = permissionPlatform === "macos";
  const isWindows = permissionPlatform === "windows";
  const showMicrophonePermission = isMacOS || isWindows;
  const showAccessibilityPermission = isMacOS;

  const allGranted = isMacOS
    ? permissions.accessibility === "granted" &&
      permissions.microphone === "granted"
    : isWindows
      ? permissions.microphone === "granted"
      : true;

  const completeOnboarding = useCallback(async () => {
    if (completedRef.current) return;
    completedRef.current = true;
    await Promise.all([refreshAudioDevices(), refreshOutputDevices()]);
    timeoutRef.current = setTimeout(() => onCompleteRef.current(), 300);
  }, [refreshAudioDevices, refreshOutputDevices]);

  const initializeInput = useCallback(() => {
    Promise.all([commands.initializeEnigo(), commands.initializeShortcuts()])
      .then(() => undefined)
      .catch((e: unknown) => {
        console.warn("Failed to initialize after permission grant:", e);
      });
  }, []);

  const hasWindowsMicrophoneAccess = useCallback(async (): Promise<boolean> => {
    const microphoneStatus =
      await commands.getWindowsMicrophonePermissionStatus();

    if (!microphoneStatus.supported) {
      return true;
    }

    return microphoneStatus.overall_access !== "denied";
  }, []);

  // Check platform and permission status on mount (once)
  useEffect(() => {
    if (initialCheckStartedRef.current) return;
    initialCheckStartedRef.current = true;
    const currentPlatform = platform();
    const nextPlatform: PermissionPlatform =
      currentPlatform === "macos"
        ? "macos"
        : currentPlatform === "windows"
          ? "windows"
          : "other";

    setPermissionPlatform(nextPlatform);

    // Skip immediately on unsupported platforms
    if (nextPlatform === "other") {
      completedRef.current = true;
      onCompleteRef.current();
      return;
    }

    const checkInitial = async () => {
      if (nextPlatform === "macos") {
        try {
          const [accessibilityGranted, microphoneGranted] = await Promise.all([
            checkAccessibilityPermission(),
            checkMicrophonePermission(),
          ]);

          // If accessibility is granted, initialize Enigo and shortcuts
          if (accessibilityGranted) {
            accessibilityInitializedRef.current = true;
            initializeInput();
          }

          const newState: PermissionsState = {
            accessibility: accessibilityGranted ? "granted" : "needed",
            microphone: microphoneGranted ? "granted" : "needed",
          };

          setPermissions(newState);

          if (accessibilityGranted && microphoneGranted) {
            await completeOnboarding();
          }
        } catch (error) {
          console.error("Failed to check macOS permissions:", error);
          toast.error(t("onboarding.permissions.errors.checkFailed"));
          setPermissions({
            accessibility: "needed",
            microphone: "needed",
          });
        }

        return;
      }

      try {
        const microphoneGranted = await hasWindowsMicrophoneAccess();

        setPermissions({
          accessibility: "granted",
          microphone: microphoneGranted ? "granted" : "needed",
        });

        if (microphoneGranted) {
          await completeOnboarding();
        }
      } catch (error) {
        console.warn("Failed to check Windows microphone permissions:", error);
        setPermissions({
          accessibility: "granted",
          microphone: "granted",
        });
        await completeOnboarding();
      }
    };

    void checkInitial();
  }, [completeOnboarding, hasWindowsMicrophoneAccess, initializeInput, t]);

  // Polling for permissions after user clicks a button
  const startPolling = useCallback(() => {
    if (pollingRef.current || permissionPlatform === null) return;

    const poll = async () => {
      try {
        if (permissionPlatform === "windows") {
          const microphoneGranted = await hasWindowsMicrophoneAccess();

          if (microphoneGranted) {
            setPermissions((prev) => ({ ...prev, microphone: "granted" }));

            if (pollingRef.current) {
              clearInterval(pollingRef.current);
              pollingRef.current = null;
            }

            await completeOnboarding();
          }

          errorCountRef.current = 0;
          return;
        }

        const [accessibilityGranted, microphoneGranted] = await Promise.all([
          checkAccessibilityPermission(),
          checkMicrophonePermission(),
        ]);

        // Side effects stay out of the state updater (React may call an
        // updater twice): initialize input handling on the transition only.
        if (accessibilityGranted && !accessibilityInitializedRef.current) {
          accessibilityInitializedRef.current = true;
          initializeInput();
        }
        setPermissions((prev) => ({
          accessibility: accessibilityGranted ? "granted" : prev.accessibility,
          microphone: microphoneGranted ? "granted" : prev.microphone,
        }));

        // If both granted, stop polling, refresh audio devices, and proceed
        if (accessibilityGranted && microphoneGranted) {
          if (pollingRef.current) {
            clearInterval(pollingRef.current);
            pollingRef.current = null;
          }
          await completeOnboarding();
        }

        // Reset error count on success
        errorCountRef.current = 0;
      } catch (error) {
        console.error("Error checking permissions:", error);
        errorCountRef.current += 1;

        if (errorCountRef.current >= MAX_POLLING_ERRORS) {
          // Stop polling after too many consecutive errors
          if (pollingRef.current) {
            clearInterval(pollingRef.current);
            pollingRef.current = null;
          }
          toast.error(t("onboarding.permissions.errors.checkFailed"));
        }
      }
    };
    pollingRef.current = setInterval(() => void poll(), 1000);
  }, [
    completeOnboarding,
    hasWindowsMicrophoneAccess,
    initializeInput,
    permissionPlatform,
    t,
  ]);

  // Cleanup polling and timeouts on unmount
  useEffect(() => {
    return () => {
      if (pollingRef.current) {
        clearInterval(pollingRef.current);
      }
      if (timeoutRef.current) {
        clearTimeout(timeoutRef.current);
      }
    };
  }, []);

  const handleGrantAccessibility = async () => {
    try {
      await requestAccessibilityPermission();
      setPermissions((prev) => ({ ...prev, accessibility: "waiting" }));
      startPolling();
    } catch (error) {
      console.error("Failed to request accessibility permission:", error);
      toast.error(t("onboarding.permissions.errors.requestFailed"));
    }
  };

  const handleGrantMicrophone = async () => {
    try {
      if (isWindows) {
        await commands.openMicrophonePrivacySettings();
      } else {
        await requestMicrophonePermission();
      }

      setPermissions((prev) => ({ ...prev, microphone: "waiting" }));
      startPolling();
    } catch (error) {
      console.error("Failed to request microphone permission:", error);
      toast.error(t("onboarding.permissions.errors.requestFailed"));
    }
  };

  const isChecking =
    permissionPlatform === null ||
    (isMacOS &&
      permissions.accessibility === "checking" &&
      permissions.microphone === "checking") ||
    (isWindows && permissions.microphone === "checking");

  // Still checking platform/initial permissions
  if (isChecking) {
    return (
      <div className="h-screen w-screen flex items-center justify-center">
        <Loader2 className="w-8 h-8 animate-spin text-sub" />
      </div>
    );
  }

  const permissionRow = (
    icon: LucideIcon,
    name: "microphone" | "accessibility",
    onGrant: () => Promise<void>,
  ) => {
    const Icon = icon;
    const status = permissions[name];
    return (
      <div className="flex items-center gap-3 px-4 py-3">
        <span className="grid h-9 w-9 shrink-0 place-items-center rounded-lg bg-brand-soft text-brand-text">
          <Icon width={17} height={17} aria-hidden />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13px] font-medium">
            {t(`onboarding.permissions.${name}.title`)}
          </h2>
          <p className="text-xs text-sub">
            {t(`onboarding.permissions.${name}.description`)}
          </p>
        </div>
        {status === "granted" ? (
          <span className="flex items-center gap-1.5 text-[13px] text-ok">
            <Check width={15} height={15} aria-hidden />
            {t("onboarding.permissions.granted")}
          </span>
        ) : status === "waiting" ? (
          <span
            className="flex items-center gap-1.5 text-[13px] text-sub"
            role="status"
          >
            <Loader2
              width={14}
              height={14}
              className="animate-spin"
              aria-hidden
            />
            {t("onboarding.permissions.waiting")}
          </span>
        ) : (
          <Button onClick={() => void onGrant()}>
            {isWindows
              ? t("accessibility.openSettings")
              : t("onboarding.permissions.grant")}
          </Button>
        )}
      </div>
    );
  };

  return (
    <OnboardingFrame
      step={onlyStep ? undefined : "permissions"}
      title={
        allGranted
          ? t("onboarding.permissions.allGranted")
          : t("onboarding.permissions.title")
      }
      description={t("onboarding.permissions.description")}
    >
      <div className="card divide-y divide-line">
        {showMicrophonePermission &&
          permissionRow(Mic, "microphone", handleGrantMicrophone)}
        {showAccessibilityPermission &&
          permissionRow(Keyboard, "accessibility", handleGrantAccessibility)}
      </div>
    </OnboardingFrame>
  );
};

export default AccessibilityOnboarding;
