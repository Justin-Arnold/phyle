import { defineStore } from 'pinia';
import { computed, shallowRef } from 'vue';
import type { AppChoices_Serialize, HostKey } from '@/api/bindings';
import type { ConflictAnswer, FileOrFolder } from '@/model/transfer';

export interface ConfirmRequest {
  readonly kind: 'confirm';
  readonly title: string;
  readonly description: string;
  readonly confirmLabel: string;
  /** The button that cancels; Cancel unless it says otherwise. */
  readonly cancelLabel?: string;
  /** Shows the confirm button as destructive. */
  readonly danger?: boolean;
}

export interface PromptRequest {
  readonly kind: 'prompt';
  readonly title: string;
  readonly description?: string;
  readonly confirmLabel: string;
  readonly value: string;
  /** The part of `value` selected when the dialog opens, such as a name without its extension. */
  readonly selection?: readonly [number, number];
}

export interface ChoiceRequest {
  readonly kind: 'choice';
  readonly title: string;
  readonly description?: string;
  readonly choices: readonly { readonly id: string; readonly label: string; readonly danger?: boolean }[];
}

/** Asks for a password, which is handed back once and never kept. */
export interface PasswordRequest {
  readonly kind: 'password';
  readonly title: string;
  readonly description?: string;
  readonly confirmLabel: string;
  /** Said under the field, such as why the last password failed. */
  readonly problem?: string;
}

/** One side of a name clash, as the conflict dialog describes it. */
export interface ConflictItem {
  readonly path: string;
  readonly type: FileOrFolder;
  /** Size in bytes; null for folders and when unknown. */
  readonly size: number | null;
  /** Last change time in whole seconds; null when unknown. */
  readonly modifiedAt: number | null;
}

/** An incoming item whose name is taken where it's going. */
export interface ConflictRequest {
  readonly kind: 'conflict';
  /** The name both items have. */
  readonly name: string;
  /** The folder the item is going into. */
  readonly destination: string;
  readonly incoming: ConflictItem;
  readonly existing: ConflictItem;
  /** The name "Keep Both" gives the incoming item. */
  readonly keepBothName: string;
  /** The answers allowed, in the order they're shown. */
  readonly choices: readonly ConflictAnswer[];
  /** How many other clashes of the same kind wait, for "Apply to all"; 0 hides it. */
  readonly others: number;
  /** Offers comparing the two files' checksums first. */
  readonly canCompare: boolean;
}

export interface ConflictReply {
  readonly answer: ConflictAnswer;
  readonly applyToAll: boolean;
}

/** Picks an app to open a file with. */
export interface OpenWithRequest {
  readonly kind: 'open-with';
  /** The file's name, for the title. */
  readonly name: string;
  readonly choices: AppChoices_Serialize;
  /** Offers showing the file in the desktop's file manager instead. */
  readonly canReveal: boolean;
}

export type OpenWithReply =
  | { readonly kind: 'app'; readonly appId: string; readonly remember: boolean }
  | { readonly kind: 'reveal' };

/** Asks whether to trust an SFTP server's key, the first time Phyle connects to it. */
export interface HostKeyRequest extends HostKey {
  readonly kind: 'host-key';
}

export type DialogRequest =
  | HostKeyRequest
  | ConfirmRequest
  | PromptRequest
  | ChoiceRequest
  | PasswordRequest
  | ConflictRequest
  | OpenWithRequest;

interface Pending {
  readonly request: DialogRequest;
  readonly resolve: (answer: unknown) => void;
}

/** What cancelling each kind of dialog answers. */
const cancelled = {
  confirm: false,
  prompt: null,
  choice: null,
  password: null,
  conflict: null,
  'open-with': null,
  'host-key': false,
} as const;

/** Dialogs asked for anywhere, shown one at a time by the dialog host. */
export const useDialogs = defineStore('dialogs', () => {
  const queue = shallowRef<readonly Pending[]>([]);
  const current = computed(() => queue.value[0]?.request ?? null);

  function ask<T>(request: DialogRequest): Promise<T> {
    return new Promise((resolve) => {
      queue.value = [...queue.value, { request, resolve: resolve as (answer: unknown) => void }];
    });
  }

  /** Answers the dialog showing and moves on to the next one. */
  function answer(value: unknown): void {
    const [first, ...rest] = queue.value;
    if (!first) {
      return;
    }
    queue.value = rest;
    first.resolve(value);
  }

  /** Closes the dialog showing as cancelled. */
  function cancel(): void {
    const request = current.value;
    if (request) {
      answer(cancelled[request.kind]);
    }
  }

  return {
    current,
    answer,
    cancel,
    /** True if confirmed; false if cancelled. */
    confirm: (request: Omit<ConfirmRequest, 'kind'>) => ask<boolean>({ kind: 'confirm', ...request }),
    /** The text entered, or null if cancelled. */
    prompt: (request: Omit<PromptRequest, 'kind'>) => ask<string | null>({ kind: 'prompt', ...request }),
    /** The id of the choice made, or null if cancelled. */
    choose: (request: Omit<ChoiceRequest, 'kind'>) => ask<string | null>({ kind: 'choice', ...request }),
    /** The password typed, or null if cancelled. */
    password: (request: Omit<PasswordRequest, 'kind'>) => ask<string | null>({ kind: 'password', ...request }),
    /** The answer to a name clash, or null if the dialog was closed, which cancels like Cancel. */
    conflict: (request: Omit<ConflictRequest, 'kind'>) => ask<ConflictReply | null>({ kind: 'conflict', ...request }),
    /** The app picked, or a request to reveal the file; null if cancelled. */
    openWith: (request: Omit<OpenWithRequest, 'kind'>) => ask<OpenWithReply | null>({ kind: 'open-with', ...request }),
    /** True if the user trusts the server's key; false if cancelled. */
    hostKey: (key: HostKey) => ask<boolean>({ kind: 'host-key', ...key }),
  };
});
