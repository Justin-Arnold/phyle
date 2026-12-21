import { defineStore } from 'pinia';
import { commands, events } from '@/api/bindings';
import { inDesktopApp } from '@/api/window';
import { useSession } from './session';
import { useDialogs } from './dialogs';

/** What the question says, for `running` jobs not yet finished. */
export function quitQuestion(running: number): { title: string; description: string } {
  const jobs = running === 1 ? '1 job hasn’t' : `${running.toLocaleString()} jobs haven’t`;
  return {
    title: 'Quit Phyle?',
    description: `${jobs} finished. You can resume ${running === 1 ? 'it' : 'them'} the next time you open Phyle.`,
  };
}

/**
 * Closing the window with jobs running: the backend holds the close and asks
 * here, and the window closes only once Quit is chosen.
 */
export const useQuitting = defineStore('quitting', () => {
  let started = false;

  /** Answers the backend's question: quits, or keeps Phyle open. */
  async function ask(running: number): Promise<void> {
    const quit = await useDialogs().confirm({
      ...quitQuestion(running),
      confirmLabel: 'Quit',
      cancelLabel: 'Keep running',
    });
    if (quit) {
      await useSession().flush();
    }
    await (quit ? commands.appQuit() : commands.appKeepRunning()).catch(() => {});
  }

  /** Starts listening for the backend's question. */
  async function start(): Promise<void> {
    if (started || !inDesktopApp()) {
      return;
    }
    started = true;
    await events.quitAsked.listen((event) => void ask(event.payload.running));
  }

  return { ask, start };
});
