import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { Dropdown, SettingContainer } from "@/components/ui";
import type { DropdownOption } from "@/components/ui/Dropdown";
import {
  CLI_NAMES,
  getAgentCliModels,
  type AgentCli,
  type AgentModel,
} from "@/lib/agentCli";
import { errorMessage } from "@/lib/utils/errors";

interface CliModelRowProps {
  cli: AgentCli;
  /** Selected model id; `""` = the CLI's own default. */
  value: string;
  onChange: (model: string) => void;
  busy?: boolean;
  /** Offer "Default" (the CLI picks). Off where an empty value would be
   * replaced by a preset default anyway. */
  allowDefault?: boolean;
  /** Description when "Default" is selected. */
  defaultDescription?: string;
}

/** "Model" for a coding-agent CLI: the models it offers on the signed-in
 * account, read from the CLI itself. Shared by AI post-processing and the
 * meeting AI so both pick models the same way. */
export const CliModelRow: React.FC<CliModelRowProps> = ({
  cli,
  value,
  onChange,
  busy = false,
  allowDefault = true,
  defaultDescription,
}) => {
  const { t } = useTranslation();
  const [list, setList] = useState<AgentModel[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const name = CLI_NAMES[cli];

  const load = useCallback(
    async (refresh: boolean) => {
      setLoading(true);
      try {
        setList(await getAgentCliModels(cli, refresh));
        setError(null);
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setLoading(false);
      }
    },
    [cli],
  );

  useEffect(() => {
    setList(null);
    setError(null);
    void load(false);
  }, [load]);

  const options: DropdownOption[] = [
    ...(allowDefault
      ? [{ value: "", label: t("agentCli.modelDefault", { name }) }]
      : []),
    ...(list ?? []).map((m) => ({ value: m.id, label: m.name })),
  ];
  // A saved model the list no longer has (or a list that failed to load)
  // still shows what is selected rather than a blank control.
  if (value && !options.some((o) => o.value === value)) {
    options.push({ value, label: value });
  }

  // The CLIs describe their models in English only; a translated note on the
  // trade-off says more in every language.
  const description = error
    ? t("agentCli.modelListFailed", { error })
    : list === null
      ? t("agentCli.modelLoading", { name })
      : value === ""
        ? (defaultDescription ??
          t("agentCli.modelDefaultDescription", { name }))
        : t("agentCli.modelChosenDescription");

  return (
    <SettingContainer
      title={t("agentCli.modelTitle")}
      description={description}
      descriptionMode="inline"
      grouped
    >
      <Dropdown
        options={options}
        selectedValue={value}
        disabled={busy}
        // Opening the menu re-reads the list (cached by the backend; a
        // failed load asks the CLI again).
        onRefresh={() => {
          if (!loading) void load(error !== null);
        }}
        onSelect={onChange}
      />
    </SettingContainer>
  );
};
