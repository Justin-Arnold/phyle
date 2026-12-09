<script setup vapor lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, useTemplateRef, watch } from 'vue';
import { commands, type EntryDetails_Serialize, type GitStatus_Serialize, type Sizes } from '@/api/bindings';
import { call, PhyleError } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import { itemCount } from '@/model/batch';
import { formatDuration, imageShape, typeLabel } from '@/model/details';
import type { Entry } from '@/model/entry';
import { formatModified, formatSize } from '@/model/format';
import { extensionOf, parseLocation } from '@/model/paths';
import { previewKind } from '@/model/previewKind';
import { folderSource } from '@/sources';
import { useJobs } from '@/stores/jobs';
import { useLayout } from '@/stores/layout';
import { useNotices } from '@/stores/notices';
import { usePane } from '@/stores/pane';
import { useQuickLook } from '@/stores/quickLook';
import { useSettings } from '@/stores/settings';
import { useWorkspace } from '@/stores/workspace';
import type { Measured } from './measured';
import MediaPreview from './MediaPreview.vue';

const workspace = useWorkspace();
const settings = useSettings();
const jobs = useJobs();
const notices = useNotices();
const layout = useLayout();
const quickLook = useQuickLook();
const pane = computed(() => usePane(workspace.activePane));
const other = computed(() => usePane(workspace.activePane === 'left' ? 'right' : 'left'));

/** How long the cursor must rest on an item before its preview loads. */
const SETTLE_MS = 120;

/** The item shown: the active pane's focused one, once the cursor has rested on it. */
const subject = shallowRef<Entry | null>(null);
const selected = shallowRef<readonly Entry[]>([]);
let settleTimer: ReturnType<typeof setTimeout> | null = null;

watch(
  () => [pane.value.focused, pane.value.selectedPaths] as const,
  ([focused, paths]) => {
    if (settleTimer !== null) {
      clearTimeout(settleTimer);
    }
    settleTimer = setTimeout(() => {
      settleTimer = null;
      subject.value = focused;
      const wanted = new Set(paths);
      selected.value = pane.value.visible.filter((entry) => wanted.has(entry.path));
    }, SETTLE_MS);
  },
  { immediate: true },
);

const details = shallowRef<EntryDetails_Serialize | null>(null);
const git = shallowRef<GitStatus_Serialize | null>(null);
const measured = shallowRef<Measured>({});
const folderItems = ref<number | null>(null);
const sizes = shallowRef<Sizes | null>(null);
const measuring = ref<string | null>(null);
const checksum = ref<string | null>(null);
const checksumState = ref<'idle' | 'working' | 'failed'>('idle');
const verifyText = ref('');
const comparison = ref<string>('');
let asked = 0;
/** Stops the listing that counts a folder's items, when the subject moves on. */
let counting: AbortController | null = null;
onBeforeUnmount(() => counting?.abort());

const settings_ = computed(() => settings.settings.dateFormat);
const isLocal = (path: string) => parseLocation(path)?.kind === 'local';

watch(subject, async (entry) => {
  const mine = ++asked;
  counting?.abort();
  counting = null;
  details.value = null;
  git.value = null;
  measured.value = {};
  folderItems.value = null;
  sizes.value = null;
  checksum.value = null;
  checksumState.value = 'idle';
  verifyText.value = '';
  comparison.value = '';
  if (!entry || !inDesktopApp()) {
    return;
  }
  const path = entry.path;
  const signal = entry.kind === 'directory' ? (counting = new AbortController()).signal : undefined;
  const [found, repository, items] = await Promise.all([
    call(commands.entryDetails(path, null)).catch(() => null),
    isLocal(path) ? call(commands.gitInfo(path)).catch(() => null) : Promise.resolve(null),
    entry.kind === 'directory'
      ? folderSource()
          .list(path, null, { signal })
          .then((listing) => listing.length)
          .catch(() => null)
      : Promise.resolve(null),
  ]);
  if (mine === asked) {
    details.value = found;
    git.value = repository;
    folderItems.value = items;
  }
});

/** The rows of the details list: a label and its value, the empty ones left out. */
const rows = computed(() => {
  const entry = subject.value;
  if (!entry) {
    return [];
  }
  const found = details.value;
  const shape = measured.value;
  const style = settings_.value;
  const kind = previewKind(entry);
  const size = found?.size ?? entry.size;
  const list: [string, string][] = [
    ['Type', typeLabel(entry)],
    ['Size', entry.kind === 'directory' ? '' : formatSize(size)],
  ];
  if (kind === 'image' && shape.width && shape.height) {
    list.push(['Dimensions', imageShape(shape.width, shape.height)]);
  }
  if (kind === 'video') {
    list.push(['Length', formatDuration(shape.duration ?? null)]);
    if (shape.width && shape.height) {
      list.push(['Frame', `${shape.width} × ${shape.height}`]);
    }
  }
  if (kind === 'audio') {
    list.push(['Length', formatDuration(shape.duration ?? null)]);
  }
  if (kind === 'text' && shape.lines !== undefined) {
    list.push(['Lines', `${shape.truncated ? 'at least ' : ''}${shape.lines.toLocaleString()}`]);
  }
  if (folderItems.value !== null) {
    list.push(['Holds', itemCount(folderItems.value)]);
  }
  list.push(
    ['Path', entry.path],
    ['Modified', formatModified(found?.modifiedAt ?? entry.modifiedAt, style)],
    ['Created', formatModified(found?.createdAt ?? null, style)],
    ['Accessed', formatModified(found?.accessedAt ?? null, style)],
    ['Extension', entry.kind === 'directory' ? '' : extensionOf(entry.name)],
    ['Hidden', entry.isHidden ? 'Yes' : 'No'],
    ['Read-only', (found?.isReadonly ?? entry.isReadonly) ? 'Yes' : 'No'],
  );
  return list.filter(([, value]) => value !== '');
});

const permissions = computed(() => {
  const perms = details.value?.permissions;
  if (!perms) {
    return null;
  }
  const owner = [perms.ownerName ?? perms.uid, perms.groupName ?? perms.gid].filter((part) => part !== null).join(':');
  return { symbolic: perms.symbolic, octal: perms.octal, owner };
});

/** A summary of several selected items. */
const summary = computed(() => {
  const items = selected.value;
  const files = items.filter((entry) => entry.kind !== 'directory');
  const total = files.reduce((sum, entry) => sum + (entry.size ?? 0), 0);
  return {
    count: items.length,
    folders: items.length - files.length,
    files: files.length,
    total,
  };
});

/** Measures what the selection, or the item shown, takes up, as a job that can be cancelled. */
async function measure(): Promise<void> {
  const items = selected.value.length > 1 ? selected.value : subject.value ? [subject.value] : [];
  if (items.length === 0 || measuring.value) {
    return;
  }
  const only = items.length === 1 ? items[0] : undefined;
  const label = only ? `Measuring “${only.name}”` : `Measuring ${itemCount(items.length)}`;
  const id = jobs.begin({ operation: 'folder-size', label });
  measuring.value = id;
  const mine = asked;
  try {
    const found = await call(commands.itemsMeasure(items.map((entry) => entry.path), id));
    jobs.end(id, { status: 'completed' });
    if (mine === asked) {
      sizes.value = found;
    }
  } catch (failure) {
    const cancelled = failure instanceof PhyleError && failure.code === 'cancelled';
    jobs.end(id, cancelled ? { status: 'cancelled' } : { status: 'failed', error: failure instanceof Error ? failure.message : String(failure) });
  } finally {
    measuring.value = null;
  }
}

const sizeText = computed(() => {
  const found = sizes.value;
  if (!found) {
    return '';
  }
  const parts = [`${formatSize(found.logicalBytes)} (${formatSize(found.diskBytes)} on disk)`, itemCount(found.files).replace('item', 'file')];
  if (found.directories > 0) {
    parts.push(itemCount(found.directories).replace('item', 'folder'));
  }
  if (found.skipped > 0) {
    parts.push(`${found.skipped.toLocaleString()} couldn’t be read`);
  }
  return parts.join(', ');
});

async function computeChecksum(): Promise<void> {
  const entry = subject.value;
  if (!entry) {
    return;
  }
  checksumState.value = 'working';
  const mine = asked;
  try {
    const found = await call(commands.checksumFile(entry.path));
    if (mine === asked) {
      checksum.value = found.hash;
      checksumState.value = 'idle';
    }
  } catch {
    if (mine === asked) {
      checksumState.value = 'failed';
    }
  }
}

// The menu's and the palette's Checksum ask for it here: it's computed once
// this tab shows the file, and the cursor goes to the field to verify it.
const verifyField = useTemplateRef<HTMLInputElement>('verifyField');
watch(
  () => [subject.value, layout.checksumWanted] as const,
  async ([entry, wanted]) => {
    if (!entry || wanted === null || entry.path !== wanted) {
      return;
    }
    layout.checksumWanted = null;
    if (checksum.value === null && checksumState.value !== 'working') {
      await computeChecksum();
    }
    await nextTick();
    verifyField.value?.focus();
  },
  { immediate: true },
);

const verified = computed(() => {
  const typed = verifyText.value.trim().toLowerCase();
  if (typed === '' || checksum.value === null) {
    return '';
  }
  return typed === checksum.value.toLowerCase() ? 'Matches the pasted hash.' : 'Doesn’t match the pasted hash.';
});

/** The file focused in the other pane, which the checksum can be compared with. */
const otherFile = computed(() => {
  const entry = other.value.focused;
  return entry && entry.kind !== 'directory' && entry.path !== subject.value?.path ? entry : null;
});

async function compareWithOther(): Promise<void> {
  const entry = subject.value;
  const against = otherFile.value;
  if (!entry || !against) {
    return;
  }
  comparison.value = 'Comparing…';
  try {
    const pair = await call(commands.checksumCompare(entry.path, against.path));
    comparison.value = pair.equal ? `Same content as “${against.name}”.` : `Different from “${against.name}”.`;
  } catch (failure) {
    comparison.value = `Couldn’t compare: ${failure instanceof Error ? failure.message : String(failure)}`;
  }
}

async function copyChecksum(): Promise<void> {
  if (checksum.value) {
    await navigator.clipboard?.writeText(checksum.value).catch(() => {});
    notices.show('Copied the SHA-256');
  }
}

const button =
  'h-6 shrink-0 rounded-sm border border-line px-2 text-xs text-fg outline-none hover:bg-elevated focus-visible:border-accent disabled:text-fg-faint';
</script>

<template>
  <div class="flex min-h-0 flex-1 flex-col overflow-y-auto">
    <p
      v-if="!subject"
      class="p-4 text-sm text-fg-faint"
    >
      Nothing selected.
    </p>
    <template v-else-if="selected.length > 1">
      <div class="flex flex-col gap-2 p-3 text-sm">
        <p class="text-md text-fg">
          {{ itemCount(summary.count) }} selected
        </p>
        <p class="text-fg-muted">
          {{ itemCount(summary.files).replace('item', 'file') }}, {{ itemCount(summary.folders).replace('item', 'folder') }}
        </p>
        <p
          v-if="summary.files > 0"
          class="text-fg-muted"
        >
          The files take {{ formatSize(summary.total) }}.
        </p>
        <div class="flex items-center gap-2">
          <button
            type="button"
            :class="button"
            :disabled="measuring !== null"
            @click="measure"
          >
            {{ measuring ? 'Measuring…' : 'Measure all' }}
          </button>
          <span
            v-if="sizeText"
            class="text-xs text-fg-muted"
          >{{ sizeText }}</span>
        </div>
      </div>
    </template>
    <template v-else>
      <MediaPreview
        class="h-56 shrink-0 border-b border-line bg-bg"
        :entry="subject"
        size="panel"
        @measured="(found: Measured) => (measured = { ...measured, ...found })"
        @expand="quickLook.show(workspace.activePane)"
      />
      <div class="flex flex-col gap-3 p-3 text-sm">
        <p class="text-md break-words text-fg">
          {{ subject.name }}
        </p>
        <dl class="flex flex-col gap-1">
          <div
            v-for="[label, value] in rows"
            :key="label"
            class="flex gap-2"
          >
            <dt class="w-20 shrink-0 text-fg-muted">
              {{ label }}
            </dt>
            <dd class="min-w-0 break-words text-fg">
              {{ value }}
            </dd>
          </div>
        </dl>
        <section
          v-if="git"
          aria-label="Git"
          class="flex flex-col gap-1"
        >
          <h3 class="text-xs font-semibold text-fg-muted">
            Git
          </h3>
          <p class="text-fg">
            {{ git.repository }}<span v-if="git.branch"> on {{ git.branch }}</span>
            <span
              v-if="git.commit"
              class="font-mono text-xs text-fg-muted"
            >{{ git.commit.slice(0, 8) }}</span>
          </p>
          <p class="text-fg-muted">
            {{ git.status }}
          </p>
          <p class="truncate text-xs text-fg-faint">
            {{ git.root }}
          </p>
        </section>
        <section
          v-if="permissions"
          aria-label="Permissions"
          class="flex flex-col gap-1"
        >
          <h3 class="text-xs font-semibold text-fg-muted">
            Permissions
          </h3>
          <p class="font-mono text-xs text-fg">
            {{ permissions.symbolic }} ({{ permissions.octal }})
          </p>
          <p
            v-if="permissions.owner"
            class="text-fg-muted"
          >
            Owned by {{ permissions.owner }}
          </p>
        </section>
        <section
          v-if="subject.kind === 'directory'"
          aria-label="Folder size"
          class="flex items-center gap-2"
        >
          <button
            type="button"
            :class="button"
            :disabled="measuring !== null"
            @click="measure"
          >
            {{ measuring ? 'Measuring…' : 'Measure size' }}
          </button>
          <span
            v-if="sizeText"
            class="text-xs text-fg-muted"
          >{{ sizeText }}</span>
        </section>
        <section
          v-else
          aria-label="Checksum"
          class="flex flex-col gap-2"
        >
          <h3 class="text-xs font-semibold text-fg-muted">
            SHA-256
          </h3>
          <div
            v-if="checksum"
            class="flex items-start gap-2"
          >
            <code class="min-w-0 flex-1 font-mono text-xs break-all text-fg">{{ checksum }}</code>
            <button
              type="button"
              :class="button"
              @click="copyChecksum"
            >
              Copy
            </button>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              v-if="!checksum"
              type="button"
              :class="button"
              :disabled="checksumState === 'working'"
              @click="computeChecksum"
            >
              {{ checksumState === 'working' ? 'Computing…' : 'Compute' }}
            </button>
            <button
              v-if="otherFile"
              type="button"
              :class="button"
              @click="compareWithOther"
            >
              Compare with “{{ otherFile.name }}”
            </button>
          </div>
          <input
            v-if="checksum"
            ref="verifyField"
            v-model="verifyText"
            type="text"
            placeholder="Paste a hash to verify"
            aria-label="A SHA-256 hash to verify against"
            spellcheck="false"
            class="h-6 w-full rounded-sm border border-line bg-bg px-2 font-mono text-xs text-fg outline-none placeholder:font-sans placeholder:text-fg-faint focus:border-accent"
          >
          <p
            v-if="verified || comparison || checksumState === 'failed'"
            class="text-xs text-fg-muted"
            role="status"
          >
            {{ checksumState === 'failed' ? 'The checksum couldn’t be computed.' : verified || comparison }}
          </p>
        </section>
      </div>
    </template>
  </div>
</template>
