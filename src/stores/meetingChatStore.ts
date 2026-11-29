// "Ask this meeting" chats, one per meeting id, kept in memory while the app
// runs (nothing is persisted). The backend is stateless: every question is
// sent together with the conversation so far.

import { create } from "zustand";
import { askMeeting, type MeetingChatMessage } from "@/lib/meeting";
import { errorMessage } from "@/lib/utils/errors";

export interface MeetingChat {
  messages: MeetingChatMessage[];
  pending: boolean;
  error: string | null;
}

export const EMPTY_CHAT: MeetingChat = {
  messages: [],
  pending: false,
  error: null,
};

interface MeetingChatState {
  chats: Record<number, MeetingChat>;
  /** Send `question` about meeting `id`. Resolves `true` once answered;
   * `false` when it failed (the question is dropped from the chat and the
   * error is set) or another question is still pending. */
  ask: (id: number, question: string) => Promise<boolean>;
  /** Empty the chat of meeting `id`. */
  clear: (id: number) => void;
  /** Drop everything kept for meeting `id` (it was deleted). */
  forget: (id: number) => void;
}

export const useMeetingChatStore = create<MeetingChatState>()((set, get) => {
  // Latest request per meeting; clear/forget bump it, so an answer that
  // arrives after them (or after a newer question) is dropped.
  const requestSeq = new Map<number, number>();
  const nextRequest = (id: number) => {
    const seq = (requestSeq.get(id) ?? 0) + 1;
    requestSeq.set(id, seq);
    return seq;
  };
  const update = (id: number, patch: Partial<MeetingChat>) =>
    set((s) => ({
      chats: { ...s.chats, [id]: { ...(s.chats[id] ?? EMPTY_CHAT), ...patch } },
    }));

  return {
    chats: {},

    ask: async (id, question) => {
      const text = question.trim();
      const current = get().chats[id] ?? EMPTY_CHAT;
      if (text.length === 0 || current.pending) return false;

      const asked: MeetingChatMessage[] = [
        ...current.messages,
        { role: "user", content: text },
      ];
      const seq = nextRequest(id);
      update(id, { messages: asked, pending: true, error: null });

      try {
        const answer = await askMeeting(id, asked);
        if (requestSeq.get(id) !== seq) return false;
        update(id, {
          messages: [...asked, { role: "assistant", content: answer }],
          pending: false,
        });
        return true;
      } catch (error) {
        if (requestSeq.get(id) !== seq) return false;
        update(id, {
          messages: current.messages,
          pending: false,
          error: errorMessage(error),
        });
        return false;
      }
    },

    clear: (id) => {
      nextRequest(id);
      update(id, { ...EMPTY_CHAT });
    },

    forget: (id) => {
      nextRequest(id);
      set((s) => {
        const { [id]: _dropped, ...rest } = s.chats;
        return { chats: rest };
      });
    },
  };
});
