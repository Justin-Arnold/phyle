import { defineStore } from 'pinia';
import { computed, ref, shallowRef } from 'vue';
import { commands, type JournalPage_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { useToolRuns } from './toolRuns';
import { useNotices } from './notices';

/** Only the list is limited. The backend checks the whole journal for the button. */
const SHOWN = 120;

export const useJournal = defineStore('journal', () => {
  const notices = useNotices();
  const page = shallowRef<JournalPage_Serialize>({ entries: [], canClear: false });
  const clearing = ref(false);
  const canClear = computed(() => page.value.canClear && !clearing.value);
  let revision = 0;

  async function refresh(): Promise<void> {
    const mine = (revision += 1);
    if (clearing.value) {
      return;
    }
    const listed = await call(commands.journalList(SHOWN)).catch(() => null);
    if (listed && mine === revision) {
      page.value = listed;
    }
  }

  async function clear(): Promise<void> {
    if (!canClear.value) {
      return;
    }
    // A list requested before this clear must never put old entries back.
    const mine = (revision += 1);
    clearing.value = true;
    try {
      page.value = await call(commands.journalClear(SHOWN));
      const tools = useToolRuns();
      if (tools.byJournal.size) await tools.refresh();
    } catch (failure) {
      notices.failed('Couldn’t clear the Log', failure);
    } finally {
      clearing.value = false;
      // A job may have changed while the command was in flight.
      if (mine !== revision) {
        void refresh();
      }
    }
  }

  return { page, canClear, refresh, clear };
});
