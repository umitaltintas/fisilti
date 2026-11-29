import { useCallback, useMemo, useState } from "react";
import { useSettings } from "../../../hooks/useSettings";
import { commands, type PostProcessProvider } from "@/bindings";
import type { ModelOption } from "./types";
import type { DropdownOption } from "../../ui/Dropdown";
import { keyHomeForProvider, type CloudProvider } from "@/lib/utils/model";
import {
  CLI_NAMES,
  isAgentCli,
  useAgentClis,
  type AgentCli,
} from "@/lib/agentCli";
import { useTranslation } from "react-i18next";

type PostProcessProviderState = {
  providerOptions: DropdownOption[];
  selectedProviderId: string;
  selectedProvider: PostProcessProvider | undefined;
  isCustomProvider: boolean;
  isAppleProvider: boolean;
  /** Set when the selected provider is a coding-agent CLI (no key, no URL;
   * models come from the CLI). */
  agentCli: AgentCli | null;
  /** Whether that CLI's command is installed (`null` while unknown). */
  agentCliInstalled: boolean | null;
  appleIntelligenceUnavailable: boolean;
  baseUrl: string;
  handleBaseUrlChange: (value: string) => void;
  isBaseUrlUpdating: boolean;
  apiKey: string;
  handleApiKeyChange: (value: string) => Promise<boolean> | boolean;
  isApiKeyUpdating: boolean;
  /** Set when this provider's key is owned by the Models page, not this tab. */
  keyHome: CloudProvider | null;
  /** Whether that shared key is actually filled in. */
  hasKeyFromModels: boolean;
  model: string;
  handleModelChange: (value: string) => void;
  modelOptions: ModelOption[];
  isModelUpdating: boolean;
  isFetchingModels: boolean;
  handleProviderSelect: (providerId: string) => Promise<void>;
  handleModelSelect: (value: string) => void;
  handleModelCreate: (value: string) => void;
  handleRefreshModels: () => void;
};

const APPLE_PROVIDER_ID = "apple_intelligence";

export const usePostProcessProviderState = (): PostProcessProviderState => {
  const {
    settings,
    isUpdating,
    setPostProcessProvider,
    updatePostProcessBaseUrl,
    updatePostProcessApiKey,
    updatePostProcessModel,
    fetchPostProcessModels,
    postProcessModelOptions,
  } = useSettings();

  // Settings are guaranteed to have providers after migration
  const providers = useMemo(
    () => settings?.post_process_providers ?? [],
    [settings?.post_process_providers],
  );

  const selectedProviderId = useMemo(() => {
    return settings?.post_process_provider_id || providers[0]?.id || "openai";
  }, [providers, settings?.post_process_provider_id]);

  const selectedProvider = useMemo(() => {
    return (
      providers.find((provider) => provider.id === selectedProviderId) ||
      providers[0]
    );
  }, [providers, selectedProviderId]);

  const isAppleProvider = selectedProvider?.id === APPLE_PROVIDER_ID;
  const agentCli = isAgentCli(selectedProvider?.id)
    ? selectedProvider.id
    : null;
  const installedClis = useAgentClis();
  const agentCliInstalled =
    agentCli && installedClis ? (installedClis[agentCli] ?? false) : null;
  const { t } = useTranslation();
  const [appleIntelligenceUnavailable, setAppleIntelligenceUnavailable] =
    useState(false);

  // Use settings directly as single source of truth
  const baseUrl = selectedProvider?.base_url ?? "";
  const apiKey = settings?.post_process_api_keys?.[selectedProviderId] ?? "";

  // Google and OpenRouter bill the same account as the transcription engines,
  // so their key is entered once on the Models page. This tab reports whether
  // it is there rather than asking for it again.
  const keyHome = keyHomeForProvider(selectedProviderId);
  const hasKeyFromModels =
    keyHome === "gemini"
      ? (settings?.gemini_api_key ?? "").trim() !== ""
      : keyHome === "openrouter"
        ? (settings?.post_process_api_keys?.["openrouter"] ?? "").trim() !== ""
        : false;
  const model = settings?.post_process_models?.[selectedProviderId] ?? "";

  // CLIs are offered only when installed (or already selected, marked as
  // missing); the custom endpoint stays last, as in the backend's defaults.
  const providerOptions = useMemo<DropdownOption[]>(() => {
    const visible = providers.filter(
      (provider) =>
        !isAgentCli(provider.id) ||
        provider.id === selectedProviderId ||
        installedClis?.[provider.id] === true,
    );
    const ordered = [
      ...visible.filter((p) => p.id !== "custom"),
      ...visible.filter((p) => p.id === "custom"),
    ];
    return ordered.map((provider) => ({
      value: provider.id,
      label:
        isAgentCli(provider.id) && installedClis?.[provider.id] === false
          ? t("agentCli.notInstalled", { name: CLI_NAMES[provider.id] })
          : provider.label,
    }));
  }, [providers, selectedProviderId, installedClis, t]);

  const handleProviderSelect = useCallback(
    async (providerId: string) => {
      // Clear error state on any selection attempt (allows dismissing the error)
      setAppleIntelligenceUnavailable(false);

      if (providerId === selectedProviderId) return;

      // Check Apple Intelligence availability before selecting
      if (providerId === APPLE_PROVIDER_ID) {
        const available = await commands.checkAppleIntelligenceAvailable();
        if (!available) {
          setAppleIntelligenceUnavailable(true);
          // Don't return - still set the provider so dropdown shows the selection
          // The backend gracefully handles unavailable Apple Intelligence
        }
      }

      await setPostProcessProvider(providerId);

      // Auto-fetch available models for the new provider so the model dropdown
      // reflects what's actually valid. Without this, a stale model value from
      // a previous provider/base_url can persist and silently 404 at runtime.
      // Skip when the provider isn't configured yet (no API key / empty base URL)
      // to avoid unnecessary backend errors.
      // A CLI's model list is read by its own row; it needs no key.
      if (providerId !== APPLE_PROVIDER_ID && !isAgentCli(providerId)) {
        const provider = providers.find((p) => p.id === providerId);
        // Google's key lives in `gemini_api_key`, so reading the map for it
        // would look unconfigured and skip the fetch even when it is set.
        const apiKey =
          keyHomeForProvider(providerId) === "gemini"
            ? (settings?.gemini_api_key ?? "")
            : (settings?.post_process_api_keys?.[providerId] ?? "");
        const hasBaseUrl = (provider?.base_url ?? "").trim() !== "";
        const hasApiKey = apiKey.trim() !== "";

        if (provider?.id === "custom" ? hasBaseUrl : hasApiKey) {
          void fetchPostProcessModels(providerId);
        }
      }
    },
    [
      selectedProviderId,
      setPostProcessProvider,
      fetchPostProcessModels,
      providers,
      settings,
    ],
  );

  const handleBaseUrlChange = useCallback(
    (value: string) => {
      if (!selectedProvider || selectedProvider.id !== "custom") {
        return;
      }
      const trimmed = value.trim();
      if (trimmed && trimmed !== baseUrl) {
        void updatePostProcessBaseUrl(selectedProvider.id, trimmed);
      }
    },
    [selectedProvider, baseUrl, updatePostProcessBaseUrl],
  );

  const handleApiKeyChange = useCallback(
    (value: string) => {
      const trimmed = value.trim();
      if (trimmed === apiKey) return true;
      return updatePostProcessApiKey(selectedProviderId, trimmed);
    },
    [apiKey, selectedProviderId, updatePostProcessApiKey],
  );

  const handleModelChange = useCallback(
    (value: string) => {
      const trimmed = value.trim();
      if (trimmed !== model) {
        void updatePostProcessModel(selectedProviderId, trimmed);
      }
    },
    [model, selectedProviderId, updatePostProcessModel],
  );

  const handleModelSelect = useCallback(
    (value: string) => {
      void updatePostProcessModel(selectedProviderId, value.trim());
    },
    [selectedProviderId, updatePostProcessModel],
  );

  const handleModelCreate = useCallback(
    (value: string) => {
      void updatePostProcessModel(selectedProviderId, value);
    },
    [selectedProviderId, updatePostProcessModel],
  );

  const handleRefreshModels = useCallback(() => {
    if (isAppleProvider || agentCli) return;
    void fetchPostProcessModels(selectedProviderId);
  }, [fetchPostProcessModels, isAppleProvider, agentCli, selectedProviderId]);

  const availableModelsRaw = useMemo(
    () => postProcessModelOptions[selectedProviderId] ?? [],
    [postProcessModelOptions, selectedProviderId],
  );

  const modelOptions = useMemo<ModelOption[]>(() => {
    const seen = new Set<string>();
    const options: ModelOption[] = [];

    const upsert = (value: string | null | undefined) => {
      const trimmed = value?.trim();
      if (!trimmed || seen.has(trimmed)) return;
      seen.add(trimmed);
      options.push({ value: trimmed, label: trimmed });
    };

    // Add available models from API
    for (const candidate of availableModelsRaw) {
      upsert(candidate);
    }

    // Ensure current model is in the list
    upsert(model);

    return options;
  }, [availableModelsRaw, model]);

  const isBaseUrlUpdating = isUpdating(
    `post_process_base_url:${selectedProviderId}`,
  );
  const isApiKeyUpdating = isUpdating(
    `post_process_api_key:${selectedProviderId}`,
  );
  const isModelUpdating = isUpdating(
    `post_process_model:${selectedProviderId}`,
  );
  const isFetchingModels = isUpdating(
    `post_process_models_fetch:${selectedProviderId}`,
  );

  const isCustomProvider = selectedProvider?.id === "custom";

  // No automatic fetching - user must click refresh button

  return {
    providerOptions,
    selectedProviderId,
    selectedProvider,
    isCustomProvider,
    isAppleProvider,
    agentCli,
    agentCliInstalled,
    appleIntelligenceUnavailable,
    baseUrl,
    handleBaseUrlChange,
    isBaseUrlUpdating,
    apiKey,
    handleApiKeyChange,
    isApiKeyUpdating,
    keyHome,
    hasKeyFromModels,
    model,
    handleModelChange,
    modelOptions,
    isModelUpdating,
    isFetchingModels,
    handleProviderSelect,
    handleModelSelect,
    handleModelCreate,
    handleRefreshModels,
  };
};
