// Batch rename: the rules that turn each name of a folder's items into a new
// one, the problems that stop the rename, and the plan that runs it in two
// passes, first to temporary names and then to the new names, so swaps and
// chains such as a→b, b→a work.

import { childPath, extensionOf, formatLocation, parentOf, parseLocation } from './paths';
import { uniqueChildName } from './transfer';

export type CaseStyle = 'keep' | 'lower' | 'upper' | 'title' | 'sentence';

/** Finds text and replaces every occurrence of it. */
export interface ReplaceRule {
  on: boolean;
  find: string;
  replacement: string;
  /** `find` is a regular expression, and `replacement` may use `$1`, `$&` and the like. */
  regex: boolean;
  matchCase: boolean;
}

/** Adds text before and after the name. */
export interface AddRule {
  on: boolean;
  prefix: string;
  suffix: string;
}

/** Numbers the items in their order, through a template such as `{name} {n}`. */
export interface NumberRule {
  on: boolean;
  /** `{name}` is the name so far, `{n}` the number. */
  template: string;
  start: number;
  step: number;
  /** The fewest digits a number has, padded with zeros: 1 to 8. */
  digits: number;
}

export interface CaseRule {
  on: boolean;
  style: CaseStyle;
}

/** The rules, applied in this order: replace, add, number, case. */
export interface RenameRules {
  replace: ReplaceRule;
  add: AddRule;
  number: NumberRule;
  letterCase: CaseRule;
  /** The rules see the whole name; otherwise only the part before the extension. */
  includeExtension: boolean;
}

/** One item to rename. */
export interface RenameItem {
  readonly path: string;
  readonly name: string;
  /** A folder's name has no extension, so the rules always see all of it. */
  readonly isFolder: boolean;
}

/** An item's old and new name in the preview, and what stops the rename, if anything. */
export interface PreviewRow {
  readonly path: string;
  readonly oldName: string;
  readonly newName: string;
  readonly changed: boolean;
  readonly problem: string | null;
}

export interface RenamePreview {
  readonly rows: readonly PreviewRow[];
  /** Why the replace rule can't run, such as a bad regular expression. */
  readonly ruleProblem: string | null;
  /** How many names change. */
  readonly changed: number;
  /** How many rows have a problem. */
  readonly problems: number;
  /** Something changes and nothing is wrong. */
  readonly ready: boolean;
}

/** One rename the backend is asked to do. */
export interface RenameStep {
  readonly from: string;
  readonly to: string;
  /** The renamed item's path before the batch began. */
  readonly item: string;
}

export interface RenamePlan {
  /** Every renamed item to its temporary name, then each on to its new name. */
  readonly steps: readonly RenameStep[];
  /** Each renamed item's old and new path, for its tags. */
  readonly moves: readonly { readonly from: string; readonly to: string }[];
}

/** Temporary names start with this; the leading dot keeps them hidden. */
export const TEMPORARY_PREFIX = '.phyle-rename-';

const MIN_DIGITS = 1;
const MAX_DIGITS = 8;

export function defaultRules(): RenameRules {
  return {
    replace: { on: false, find: '', replacement: '', regex: false, matchCase: false },
    add: { on: false, prefix: '', suffix: '' },
    number: { on: false, template: '{name} {n}', start: 1, step: 1, digits: 1 },
    letterCase: { on: false, style: 'keep' },
    includeExtension: false,
  };
}

/**
 * A name split where the rules stop: `stem` before the extension and
 * `extension` with its dot, as typed. Folders, dot-files such as `.bashrc` and
 * names with no extension are all stem.
 */
export function splitName(name: string, isFolder: boolean): { stem: string; extension: string } {
  if (isFolder || extensionOf(name) === '') {
    return { stem: name, extension: '' };
  }
  const dot = name.lastIndexOf('.');
  return { stem: name.slice(0, dot), extension: name.slice(dot) };
}

export type Replacer = { readonly ok: true; readonly apply: (text: string) => string } | { readonly ok: false; readonly error: string };

const unchanged = (text: string) => text;

/** Escapes what a regular expression treats as syntax, so `text` matches itself. */
function escapeRegExp(text: string): string {
  return text.replace(/[\\^$.*+?()[\]{}|/]/g, '\\$&');
}

/** The replace rule as a function, or why it can't be one: a bad regular expression. */
export function replacerOf(rule: ReplaceRule): Replacer {
  if (!rule.on || rule.find === '') {
    return { ok: true, apply: unchanged };
  }
  if (!rule.regex) {
    // A function gives the replacement as typed, with no `$` patterns.
    const literal = () => rule.replacement;
    if (rule.matchCase) {
      return { ok: true, apply: (text) => text.replaceAll(rule.find, literal) };
    }
    const pattern = new RegExp(escapeRegExp(rule.find), 'giu');
    return { ok: true, apply: (text) => text.replace(pattern, literal) };
  }
  try {
    const pattern = new RegExp(rule.find, rule.matchCase ? 'gu' : 'giu');
    return { ok: true, apply: (text) => text.replace(pattern, rule.replacement) };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : String(error) };
  }
}

/** A letter that follows none of these starts a word in Title Case. */
const WORD_START = /(^|[^\p{L}\p{M}\p{N}'’])(\p{L})/gu;
const FIRST_LETTER = /\p{L}/u;

/** `text` in the case `style` asks for. */
export function changeCase(text: string, style: CaseStyle): string {
  switch (style) {
    case 'keep':
      return text;
    case 'lower':
      return text.toLowerCase();
    case 'upper':
      return text.toUpperCase();
    case 'title':
      return text.toLowerCase().replace(WORD_START, (_match, before: string, letter: string) => before + letter.toUpperCase());
    case 'sentence':
      return text.toLowerCase().replace(FIRST_LETTER, (letter) => letter.toUpperCase());
  }
}

/** A whole number from what a number field gave, or `fallback` when it gave none. */
function wholeOr(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.trunc(value) : fallback;
}

/** The number rule with its numbers made whole and its digits kept to 1–8. */
export function settledNumberRule(rule: NumberRule): NumberRule {
  const digits = Math.min(MAX_DIGITS, Math.max(MIN_DIGITS, wholeOr(rule.digits, MIN_DIGITS)));
  return { ...rule, start: wholeOr(rule.start, 1), step: wholeOr(rule.step, 1), digits };
}

/** `value` with at least `digits` digits, padded with zeros after any minus sign. */
export function formatNumber(value: number, digits: number): string {
  const sign = value < 0 ? '-' : '';
  return sign + String(Math.abs(value)).padStart(digits, '0');
}

/** The template with `{name}` and `{n}` filled in, in one pass, so a name holding `{n}` stays as it is. */
export function fillTemplate(template: string, name: string, number: string): string {
  return template.replace(/\{(name|n)\}/g, (_match, key: string) => (key === 'name' ? name : number));
}

/** The new name of the `index`th item. `replace` is the replace rule, from `replacerOf`. */
export function newNameOf(item: RenameItem, index: number, rules: RenameRules, replace: (text: string) => string): string {
  const { stem, extension } = rules.includeExtension
    ? { stem: item.name, extension: '' }
    : splitName(item.name, item.isFolder);
  let text = replace(stem);
  if (rules.add.on) {
    text = rules.add.prefix + text + rules.add.suffix;
  }
  if (rules.number.on) {
    const number = settledNumberRule(rules.number);
    text = fillTemplate(number.template, text, formatNumber(number.start + index * number.step, number.digits));
  }
  if (rules.letterCase.on) {
    text = changeCase(text, rules.letterCase.style);
  }
  return text + extension;
}

/** Why `name` can't name an item, or null when it can. */
export function badName(name: string): string | null {
  if (name.trim() === '') {
    return 'A name can’t be empty.';
  }
  if (name.includes('/')) {
    return 'A name can’t contain “/”.';
  }
  if (name === '.' || name === '..') {
    return `“${name}” can’t be used as a name.`;
  }
  if (name.includes('\0')) {
    return 'A name can’t contain a NUL character.';
  }
  return null;
}

export const DUPLICATE_PROBLEM = 'Another item gets this name too.';
export const TAKEN_PROBLEM = 'An item that isn’t being renamed has this name.';

/**
 * Each item's old and new name, and what stops the rename. `folderNames` are
 * the names of everything in the folder; those of items not in the batch are
 * taken. Names compare case-sensitively, as Linux does.
 */
export function previewRenames(
  items: readonly RenameItem[],
  rules: RenameRules,
  folderNames: Iterable<string>,
): RenamePreview {
  const replacer = replacerOf(rules.replace);
  const replace = replacer.ok ? replacer.apply : unchanged;
  const newNames = items.map((item, index) => newNameOf(item, index, rules, replace));

  const uses = new Map<string, number>();
  for (const name of newNames) {
    uses.set(name, (uses.get(name) ?? 0) + 1);
  }
  const inBatch = new Set(items.map((item) => item.name));
  const takenByOthers = new Set([...folderNames].filter((name) => !inBatch.has(name)));

  const rows = items.map((item, index): PreviewRow => {
    const newName = newNames[index] ?? item.name;
    const changed = newName !== item.name;
    const problem =
      (changed ? badName(newName) : null) ??
      ((uses.get(newName) ?? 0) > 1 ? DUPLICATE_PROBLEM : null) ??
      (changed && takenByOthers.has(newName) ? TAKEN_PROBLEM : null);
    return { path: item.path, oldName: item.name, newName, changed, problem };
  });

  const ruleProblem = replacer.ok ? null : replacer.error;
  const changed = rows.filter((row) => row.changed).length;
  const problems = rows.filter((row) => row.problem !== null).length;
  return { rows, ruleProblem, changed, problems, ready: ruleProblem === null && problems === 0 && changed > 0 };
}

/**
 * The renames that carry out a preview in `folder`: each changed item to a
 * temporary name, then each on to its new name. Unchanged items are left out.
 * Temporary names are made from `token` and never match a name in
 * `folderNames`, an old or new name, or each other. Null when a row has a
 * problem or a path can't be made.
 */
export function planRenames(
  folder: string,
  rows: readonly PreviewRow[],
  folderNames: Iterable<string>,
  token: string,
): RenamePlan | null {
  if (rows.some((row) => row.problem !== null)) {
    return null;
  }
  const avoid = new Set([...folderNames, ...rows.flatMap((row) => [row.oldName, row.newName])]);
  const toTemporary: RenameStep[] = [];
  const toNew: RenameStep[] = [];
  for (const [index, row] of rows.entries()) {
    if (!row.changed) {
      continue;
    }
    const temporaryName = uniqueChildName(`${TEMPORARY_PREFIX}${token}-${index}`, avoid);
    avoid.add(temporaryName);
    const temporary = childPath(folder, temporaryName);
    const to = childPath(folder, row.newName);
    if (temporary === null || to === null) {
      return null;
    }
    toTemporary.push({ from: row.path, to: temporary, item: row.path });
    toNew.push({ from: temporary, to, item: row.path });
  }
  return {
    steps: [...toTemporary, ...toNew],
    moves: toNew.map((step) => ({ from: step.item, to: step.to })),
  };
}

/** The renames that undo `done`, newest first. */
export function undoSteps(done: readonly RenameStep[]): RenameStep[] {
  return [...done].reverse().map((step) => ({ from: step.to, to: step.from, item: step.item }));
}

/**
 * Where items are left when undoing stopped before `remaining`, the undo
 * steps not run: each item once, at the place its first remaining step
 * starts from.
 */
export function leftOver(remaining: readonly RenameStep[]): { readonly item: string; readonly at: string }[] {
  const seen = new Set<string>();
  const left: { item: string; at: string }[] = [];
  for (const step of remaining) {
    if (!seen.has(step.item)) {
      seen.add(step.item);
      left.push({ item: step.item, at: step.from });
    }
  }
  return left;
}

/** Whether every path lies directly inside `folder`. */
export function allDirectlyIn(paths: readonly string[], folder: string): boolean {
  const location = parseLocation(folder);
  if (location === null) {
    return false;
  }
  const tidy = formatLocation(location);
  return paths.every((path) => parentOf(path) === tidy);
}
