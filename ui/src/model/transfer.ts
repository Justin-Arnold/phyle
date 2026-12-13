// Planning a copy or move before it goes to the backend: refusing what can't
// be done, finding the names already taken in the destination folder, and
// answering each conflict in turn. Every function returns a new plan and
// leaves the one it was given as it was.

import type { BatchItem_Deserialize, Symlinks } from '../api/bindings';
import { dropMode, type DropMode, type DropModifiers } from './drop';
import type { EntryKind } from './entry';
import { childPath, formatLocation, isSameOrInside, parseLocation } from './paths';

export type TransferMode = DropMode;

/** What a transfer does with a symlink: copy the link itself, or what it points to. */
export type SymlinkPolicy = Symlinks;

/** File or folder, for each side of a conflict. Symlinks and other items count as files. */
export type FileOrFolder = 'file' | 'folder';

/** One item picked to copy or move. */
export interface TransferSource {
  readonly path: string;
  readonly name: string;
  readonly kind: EntryKind;
  /** Last change time in whole seconds; "if newer" and "if older" skip the item while it is unknown. */
  readonly modifiedAt?: number | null;
}

/** One item already in the destination folder. */
export interface ListedItem {
  readonly name: string;
  readonly kind: EntryKind;
  readonly modifiedAt?: number | null;
}

export interface TransferRequest {
  readonly sources: readonly TransferSource[];
  /** The folder the items go into. */
  readonly destination: string;
  readonly mode: TransferMode;
  /** The destination folder's current listing. */
  readonly listing: readonly ListedItem[];
  /** The symlink policy to use; a remote destination always follows links. */
  readonly symlinks: SymlinkPolicy;
}

/** Why a transfer can't be planned. */
export type TransferRefusal =
  | { readonly reason: 'empty-selection' }
  /** The destination is no location. */
  | { readonly reason: 'invalid-destination'; readonly destination: string }
  /** These items' names can't sit inside a folder (empty, `.`, `..`, or holding `/`). */
  | { readonly reason: 'invalid-name'; readonly paths: readonly string[] }
  /** The destination is one of these items or lies inside it. */
  | { readonly reason: 'into-itself'; readonly paths: readonly string[] }
  /** These items already sit in the destination folder. */
  | { readonly reason: 'onto-itself'; readonly paths: readonly string[] };

export type ConflictAnswer = 'skip' | 'keep-both' | 'replace' | 'if-newer' | 'if-older' | 'cancel';

/** The answers a file conflict allows, in the order a dialog shows them. */
export const FILE_ANSWERS: readonly ConflictAnswer[] = ['skip', 'keep-both', 'replace', 'if-newer', 'if-older', 'cancel'];

/**
 * The answers a folder conflict allows. A clash between two items of the same
 * batch allows these too, since which of them lands last isn't known.
 */
export const FOLDER_ANSWERS: readonly ConflictAnswer[] = ['skip', 'keep-both', 'cancel'];

export interface ConflictSide {
  readonly type: FileOrFolder;
  /** Last change time in whole seconds; null when unknown. */
  readonly modifiedAt: number | null;
}

/** An incoming item whose name is already taken in the destination. */
export interface TransferConflict {
  /** The incoming item, as an index into the plan's sources. */
  readonly item: number;
  /** The name both sides have. */
  readonly name: string;
  readonly incoming: ConflictSide & { readonly path: string };
  readonly existing: ConflictSide & {
    /**
     * The earlier item of this batch planned under the same name, as an index
     * into the plan's sources; null when the name is in the destination's listing.
     */
    readonly plannedBy: number | null;
  };
  /** Which "Apply to all" answer it takes: folder when either side is a folder. */
  readonly group: FileOrFolder;
  /** The answers it allows. */
  readonly choices: readonly ConflictAnswer[];
  /** The answer given to it, by itself or through "Apply to all"; null while it waits. */
  readonly answer: ConflictAnswer | null;
}

export type TransferStatus = 'asking' | 'ready' | 'cancelled';

export interface TransferPlan {
  readonly mode: TransferMode;
  /** The destination folder, tidied. */
  readonly destination: string;
  /** The symlink policy every item carries. */
  readonly symlinks: SymlinkPolicy;
  readonly sources: readonly TransferSource[];
  readonly listing: readonly ListedItem[];
  /** The answer given to each source's own conflict, one slot per source; null where none was given. */
  readonly answers: readonly (ConflictAnswer | null)[];
  /** The "Apply to all" answers, kept apart for file and folder conflicts. */
  readonly applyToAll: { readonly file: ConflictAnswer | null; readonly folder: ConflictAnswer | null };
  /**
   * Every conflict found, in source order. Those after the first unanswered
   * one are found as if it kept its name, so a "keep both" answer to it can
   * add or remove a later conflict.
   */
  readonly conflicts: readonly TransferConflict[];
  /** The index in `conflicts` of the first one still waiting for an answer; null when none waits. */
  readonly next: number | null;
  /** Asking while a conflict waits, ready once every conflict is answered, or cancelled. */
  readonly status: TransferStatus;
}

export type PlanResult =
  | { readonly ok: true; readonly plan: TransferPlan }
  | { readonly ok: false; readonly refusal: TransferRefusal };

export interface AnswerOptions {
  /** Also give this answer to every other unanswered conflict of the same group, file or folder. */
  readonly applyToAll?: boolean;
}

/** An item left out of the batch. */
export interface SkippedItem {
  readonly path: string;
  readonly name: string;
  /** Skipped when asked, or left out by "if newer" or "if older". */
  readonly reason: 'skip' | 'not-newer' | 'not-older';
}

/** What a ready plan sends to the backend. */
export interface TransferBatch {
  readonly items: BatchItem_Deserialize[];
  readonly skipped: readonly SkippedItem[];
}

/**
 * Copy or move for a drag. Ctrl or Alt copies and Shift moves; otherwise
 * items move within one device and copy between devices.
 */
export function defaultTransferMode(sameDevice: boolean, modifiers: DropModifiers): TransferMode {
  return dropMode(modifiers, sameDevice);
}

/**
 * The first free name of `name`, `name-1`, `name-2`, … `name-999`, appended to
 * the whole name, extension included (`a.txt-1`), as the backend's
 * `unique_child` picks. A blank name becomes `item`. Where the backend gives
 * up after `name-999` and adds random letters, this keeps counting.
 */
export function uniqueChildName(name: string, taken: Pick<ReadonlySet<string>, 'has'>): string {
  const base = name.trim() === '' ? 'item' : name;
  if (!taken.has(base)) {
    return base;
  }

  for (let index = 1; ; index += 1) {
    const candidate = `${base}-${index}`;
    if (!taken.has(candidate)) {
      return candidate;
    }
  }
}

/**
 * Plans copying or moving `sources` into `destination`, or says why it can't.
 * The plan finds each name already taken there, compared case-sensitively as
 * Linux does, and asks about the first.
 */
export function planTransfer(request: TransferRequest): PlanResult {
  const { sources } = request;
  if (sources.length === 0) {
    return refuse({ reason: 'empty-selection' });
  }

  const location = parseLocation(request.destination);
  if (location === null) {
    return refuse({ reason: 'invalid-destination', destination: request.destination });
  }
  const destination = formatLocation(location);

  const badNames = sources.filter((source) => childPath(destination, source.name) === null);
  if (badNames.length > 0) {
    return refuse({ reason: 'invalid-name', paths: badNames.map((source) => source.path) });
  }

  const intoItself = sources.filter((source) => isSameOrInside(destination, source.path));
  if (intoItself.length > 0) {
    return refuse({ reason: 'into-itself', paths: intoItself.map((source) => source.path) });
  }

  const ontoItself = sources.filter((source) => childPath(destination, source.name) === tidy(source.path));
  if (ontoItself.length > 0) {
    return refuse({ reason: 'onto-itself', paths: ontoItself.map((source) => source.path) });
  }

  return {
    ok: true,
    plan: settle({
      mode: request.mode,
      destination,
      symlinks: location.kind === 'remote' ? 'follow' : request.symlinks,
      sources,
      listing: request.listing,
      answers: sources.map(() => null),
      applyToAll: { file: null, folder: null },
    }),
  };
}

/**
 * The plan after answering `plan.conflicts[conflictIndex]`. With
 * `applyToAll`, the answer also goes to every unanswered conflict of the same
 * group that allows it. `cancel` cancels the whole plan. An answer the
 * conflict doesn't allow, an index with no conflict, or a cancelled plan
 * returns `plan` itself.
 */
export function answerConflict(
  plan: TransferPlan,
  conflictIndex: number,
  answer: ConflictAnswer,
  options: AnswerOptions = {},
): TransferPlan {
  const conflict = plan.conflicts[conflictIndex];
  if (plan.status === 'cancelled' || conflict === undefined || !conflict.choices.includes(answer)) {
    return plan;
  }

  if (answer === 'cancel') {
    return { ...plan, next: null, status: 'cancelled' };
  }

  const answers = plan.answers.slice();
  answers[conflict.item] = answer;
  const applyToAll = options.applyToAll ? { ...plan.applyToAll, [conflict.group]: answer } : plan.applyToAll;
  return settle({ ...plan, answers, applyToAll });
}

/** The conflict waiting for an answer, or null when none waits. */
export function nextConflict(plan: TransferPlan): TransferConflict | null {
  return plan.next === null ? null : (plan.conflicts[plan.next] ?? null);
}

/**
 * The name "Keep Both" would give the incoming item of
 * `plan.conflicts[conflictIndex]`, as the batch would then send it; null when
 * the conflict doesn't allow keeping both.
 */
export function keepBothName(plan: TransferPlan, conflictIndex: number): string | null {
  const conflict = plan.conflicts[conflictIndex];
  if (conflict === undefined || !conflict.choices.includes('keep-both')) {
    return null;
  }
  const { outcomes } = walk({ ...plan, answers: plan.answers.with(conflict.item, 'keep-both') });
  const outcome = outcomes[conflict.item];
  return outcome?.kind === 'send' ? outcome.name : null;
}

/**
 * The items to send to the backend and the ones left out. Replaced items
 * carry `overwrite`, kept-both items go to their new name, and every item
 * carries the plan's symlink policy. Null until every conflict is answered,
 * and for a cancelled plan.
 */
export function transferBatch(plan: TransferPlan): TransferBatch | null {
  if (plan.status !== 'ready') {
    return null;
  }

  const symlinkMode: Symlinks = plan.symlinks;
  const items: BatchItem_Deserialize[] = [];
  const skipped: SkippedItem[] = [];

  walk(plan).outcomes.forEach((outcome, index) => {
    const source = plan.sources[index];
    if (source === undefined) {
      return;
    }

    switch (outcome.kind) {
      case 'send':
        items.push({
          from: source.path,
          to: targetPath(plan.destination, outcome.name),
          overwrite: outcome.overwrite,
          symlinkMode,
        });
        break;
      case 'skip':
        skipped.push({ path: source.path, name: source.name, reason: outcome.reason });
        break;
      case 'wait':
        break;
    }
  });

  return { items, skipped };
}

/** The parts of a plan its conflicts are worked out from. */
type PlanInputs = Omit<TransferPlan, 'conflicts' | 'next' | 'status'>;

/** What happens to one source: it goes under a name, it is left out, or it waits for an answer. */
type Outcome =
  | { readonly kind: 'send'; readonly name: string; readonly overwrite: boolean }
  | { readonly kind: 'skip'; readonly reason: SkippedItem['reason'] }
  | { readonly kind: 'wait' };

/** A name taken in the destination, by a listed item or by an earlier source. */
type Taken = ConflictSide & { readonly plannedBy: number | null };

/** Works out the conflicts of a plan and which one waits. */
function settle(inputs: PlanInputs): TransferPlan {
  const { conflicts } = walk(inputs);
  const next = conflicts.findIndex((conflict) => conflict.answer === null);
  return {
    ...inputs,
    conflicts,
    next: next === -1 ? null : next,
    status: next === -1 ? 'ready' : 'asking',
  };
}

/**
 * Goes through the sources in order, giving each the name it asks for unless
 * a listed item or an earlier source has it. A clash becomes a conflict, and
 * its answer, if any, decides the source's name.
 */
function walk(plan: PlanInputs): { conflicts: TransferConflict[]; outcomes: Outcome[] } {
  const taken = new Map<string, Taken>();
  for (const item of plan.listing) {
    taken.set(item.name, { type: typeOf(item.kind), modifiedAt: item.modifiedAt ?? null, plannedBy: null });
  }

  const conflicts: TransferConflict[] = [];
  const outcomes: Outcome[] = [];

  plan.sources.forEach((source, index) => {
    const incoming: ConflictSide = { type: typeOf(source.kind), modifiedAt: source.modifiedAt ?? null };
    const claim = (name: string, overwrite: boolean): Outcome => {
      taken.set(name, { ...incoming, plannedBy: index });
      return { kind: 'send', name, overwrite };
    };

    const existing = taken.get(source.name);
    if (existing === undefined) {
      outcomes.push(claim(source.name, false));
      return;
    }

    const group: FileOrFolder = incoming.type === 'folder' || existing.type === 'folder' ? 'folder' : 'file';
    const choices = group === 'folder' || existing.plannedBy !== null ? FOLDER_ANSWERS : FILE_ANSWERS;
    // An answer counts only while the conflict allows it: an earlier answer
    // can turn a clash with a listed item into one with another source.
    const allowed = (candidate: ConflictAnswer | null | undefined): candidate is ConflictAnswer =>
      candidate !== null && candidate !== undefined && choices.includes(candidate);
    const own = plan.answers[index];
    const remembered = plan.applyToAll[group];
    const answer = allowed(own) ? own : allowed(remembered) ? remembered : null;

    conflicts.push({
      item: index,
      name: source.name,
      incoming: { ...incoming, path: source.path },
      existing,
      group,
      choices,
      answer,
    });

    switch (answer) {
      case null:
      case 'cancel':
        outcomes.push({ kind: 'wait' });
        break;
      case 'skip':
        outcomes.push({ kind: 'skip', reason: 'skip' });
        break;
      case 'keep-both':
        outcomes.push(claim(uniqueChildName(source.name, taken), false));
        break;
      case 'replace':
        outcomes.push(claim(source.name, true));
        break;
      case 'if-newer':
        outcomes.push(
          compareTimes(incoming, existing) > 0 ? claim(source.name, true) : { kind: 'skip', reason: 'not-newer' },
        );
        break;
      case 'if-older':
        outcomes.push(
          compareTimes(incoming, existing) < 0 ? claim(source.name, true) : { kind: 'skip', reason: 'not-older' },
        );
        break;
    }
  });

  return { conflicts, outcomes };
}

/** Above zero when `a` changed later than `b`, below zero when earlier; zero when equal or either time is unknown. */
function compareTimes(a: ConflictSide, b: ConflictSide): number {
  if (a.modifiedAt === null || b.modifiedAt === null) {
    return 0;
  }
  return Math.sign(a.modifiedAt - b.modifiedAt);
}

function typeOf(kind: EntryKind): FileOrFolder {
  return kind === 'directory' ? 'folder' : 'file';
}

/** The path of `name` in the destination. Names are checked when the plan is made, so this always has one. */
function targetPath(destination: string, name: string): string {
  const path = childPath(destination, name);
  if (path === null) {
    throw new Error(`No path for “${name}” in ${destination}`);
  }
  return path;
}

/** A location string as the backend writes it; anything that is no location stays as it is. */
function tidy(path: string): string {
  const location = parseLocation(path);
  return location === null ? path : formatLocation(location);
}

function refuse(refusal: TransferRefusal): PlanResult {
  return { ok: false, refusal };
}
