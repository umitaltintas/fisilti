import { create } from "zustand";

/** One dictation to show, and the search it was found with. */
export interface DictationRequest {
  id: number;
  query: string;
}

interface DictationsStore {
  /** Asked for from elsewhere (the command menu); the Dictations page takes
   * it and clears it. */
  openRequest: DictationRequest | null;
  requestOpen: (request: DictationRequest) => void;
  clearOpenRequest: () => void;
}

export const useDictationsStore = create<DictationsStore>()((set) => ({
  openRequest: null,
  requestOpen: (openRequest) => set({ openRequest }),
  clearOpenRequest: () => set({ openRequest: null }),
}));
