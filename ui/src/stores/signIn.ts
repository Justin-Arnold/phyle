import { defineStore } from 'pinia';
import { commands, events, type RemotePrompt } from '@/api/bindings';
import { inDesktopApp } from '@/api/window';
import { useDialogs } from './dialogs';
import { useDrives } from './drives';

/**
 * Puts what a server asks at a login, such as a second-factor code, to the
 * person, and sends their answers back. The backend withdraws questions it
 * stopped waiting for.
 */
export const useSignIn = defineStore('signIn', () => {
  let started = false;
  let stopListening: (() => void) | null = null;

  async function ask(prompt: RemotePrompt): Promise<void> {
    const remote = useDrives().remotes.find((each) => each.id === prompt.id)?.drive.name ?? prompt.id;
    const answers = await useDialogs().signIn({
      request: prompt.request,
      remote,
      name: prompt.name,
      instruction: prompt.instruction,
      prompts: prompt.prompts,
    });
    // An answer the login no longer waits for goes nowhere.
    await commands.remoteAnswer(prompt.request, answers).catch(() => false);
  }

  function withdrawn(request: number): void {
    useDialogs().withdraw((each) => each.kind === 'sign-in' && each.request === request);
  }

  function start(): void {
    if (started || !inDesktopApp()) {
      return;
    }
    started = true;
    void Promise.all([
      events.remotePrompt.listen(({ payload }) => void ask(payload)),
      events.remotePromptClosed.listen(({ payload }) => withdrawn(payload.request)),
    ]).then((unlistens) => {
      const unlisten = () => unlistens.forEach((each) => each());
      if (started) {
        stopListening = unlisten;
      } else {
        unlisten();
      }
    });
  }

  function stop(): void {
    started = false;
    stopListening?.();
    stopListening = null;
  }

  return { start, stop };
});
