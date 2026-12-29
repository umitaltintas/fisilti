import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { MAX_TERM_LENGTH, useDictionary } from "@/hooks/useDictionary";

interface AddToDictionaryProps {
  /** The words selected in the dictation, if any. */
  heard: string;
  onClose: () => void;
}

/** Teach the dictionary from a dictation: what was heard, and what it should
 * have been. Without the first it is a plain term. */
export const AddToDictionary: React.FC<AddToDictionaryProps> = ({
  heard,
  onClose,
}) => {
  const { t } = useTranslation();
  const { addWords, addRule } = useDictionary();
  const [from, setFrom] = useState(heard.slice(0, MAX_TERM_LENGTH));
  const [to, setTo] = useState("");

  const closeOnEscape = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") onClose();
  };

  const save = async (event: React.FormEvent) => {
    event.preventDefault();
    const term = to.trim();
    if (term === "") return;
    if (from.trim() !== "" && from.trim() !== term) await addRule(from, term);
    else await addWords([term]);
    toast.success(t("dictionary.added", { term }));
    onClose();
  };

  return (
    <form
      onSubmit={(event) => void save(event)}
      className="flex flex-wrap items-end gap-2 rounded-lg bg-background p-3"
    >
      <label className="min-w-32 flex-1 space-y-1 text-xs text-sub">
        <span>{t("dictionary.rules.from")}</span>
        <Input
          type="text"
          variant="compact"
          className="w-full text-text"
          value={from}
          maxLength={MAX_TERM_LENGTH}
          onChange={(event) => setFrom(event.target.value)}
          onKeyDown={closeOnEscape}
        />
      </label>
      <label className="min-w-32 flex-1 space-y-1 text-xs text-sub">
        <span>{t("dictionary.rules.to")}</span>
        <Input
          type="text"
          variant="compact"
          className="w-full text-text"
          value={to}
          maxLength={MAX_TERM_LENGTH}
          onChange={(event) => setTo(event.target.value)}
          onKeyDown={closeOnEscape}
          // The form opens on request, for this field.
          // eslint-disable-next-line jsx-a11y/no-autofocus
          autoFocus
        />
      </label>
      <Button variant="ghost" onClick={onClose}>
        {t("common.cancel")}
      </Button>
      <Button type="submit" disabled={to.trim() === ""}>
        {t("common.add")}
      </Button>
    </form>
  );
};
