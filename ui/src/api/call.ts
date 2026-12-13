import type { BatchReport_Serialize, CommandError_Serialize, ErrorKind } from './bindings';

/** What a generated command returns: its data, or the backend's error. */
type Outcome<T> = { status: 'ok'; data: T } | { status: 'error'; error: CommandError_Serialize };

/**
 * An error from a Phyle command. `code` is the backend's error kind, or `ipc`
 * when Tauri itself refused the call (an unknown command, bad arguments),
 * which it reports as plain text.
 */
export class PhyleError extends Error {
  readonly code: ErrorKind | 'ipc';
  readonly path: string | null;
  /** For a copy, move or delete that didn't fully succeed: what happened to each item. */
  readonly batch: BatchReport_Serialize | null;

  constructor(
    code: ErrorKind | 'ipc',
    message: string,
    path: string | null = null,
    batch: BatchReport_Serialize | null = null,
  ) {
    super(message);
    this.name = 'PhyleError';
    this.code = code;
    this.path = path;
    this.batch = batch;
  }
}

function isCommandError(value: unknown): value is CommandError_Serialize {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as { code?: unknown }).code === 'string' &&
    typeof (value as { message?: unknown }).message === 'string'
  );
}

/** Awaits a command and returns its data, or throws a `PhyleError`. */
export async function call<T>(pending: Promise<Outcome<T>>): Promise<T> {
  const outcome = await pending;
  if (outcome.status === 'ok') {
    return outcome.data;
  }

  const error: unknown = outcome.error;
  if (isCommandError(error)) {
    throw new PhyleError(error.code, error.message, error.path ?? null, error.batch ?? null);
  }
  throw new PhyleError('ipc', typeof error === 'string' ? error : 'The backend returned an error Phyle could not read.');
}
