<script setup vapor lang="ts">
import { computed, ref, watch } from 'vue';
import {
  DialogContent,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItemIndicator,
  DropdownMenuLabel,
  DropdownMenuPortal,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  ListboxContent,
  ListboxFilter,
  ListboxItem,
  ListboxRoot,
} from 'reka-ui/vapor';
import type { Hit_Serialize } from '@/api/bindings';
import { formatModified, formatName, formatPath, formatSize } from '@/model/format';
import { highlightRuns, parseExtensions, searchChips, snippetRuns, type SearchFilters, type SearchMatch } from '@/model/search';
import { useSearch } from '@/stores/search';
import { useSettings } from '@/stores/settings';

const search = useSearch();
const settings = useSettings();
const chosen = ref<string | undefined>(undefined);
const extensionsText = ref('');

const chips = computed(() => searchChips(search.filters));
const contents = computed(() => search.filters.match !== 'names');

watch(
  () => search.filters.extensions,
  (extensions) => {
    extensionsText.value = extensions.join(' ');
  },
  { immediate: true },
);

function set(change: Partial<SearchFilters>): void {
  search.setFilters({ ...search.filters, ...change });
}

function applyExtensions(): void {
  set({ extensions: parseExtensions(extensionsText.value) });
}

function onChosen(path: unknown): void {
  const hit = search.results.find((each) => each.path === path);
  if (hit) {
    void search.reveal(hit);
  }
}

const MATCHES: { id: SearchMatch; label: string }[] = [
  { id: 'names', label: 'Names' },
  { id: 'contents', label: 'Contents' },
  { id: 'both', label: 'Both' },
];

const status = computed(() => {
  const { scanned, matched } = search.counts;
  switch (search.state) {
    case 'searching':
      return `Searching… ${scanned.toLocaleString()} looked at, ${matched.toLocaleString()} found`;
    case 'done':
      return matched === 0
        ? 'No matches'
        : `${matched.toLocaleString()} found${matched > search.results.length ? `, the best ${search.results.length} shown` : ''}`;
    case 'stopped':
      return 'Stopped';
    case 'failed':
      return search.problem ?? 'The search failed';
    default:
      return search.root ? `In ${search.root}` : '';
  }
});

const hitDetail = (hit: Hit_Serialize) =>
  [hit.kind === 'directory' ? 'Folder' : formatSize(hit.size), formatModified(hit.modifiedAt, settings.settings.dateFormat)]
    .filter(Boolean)
    .join(' · ');

const item =
  'flex h-7 items-center gap-2 rounded-sm px-2 outline-none data-highlighted:bg-selection data-disabled:text-fg-faint';
const control =
  'h-6 shrink-0 rounded-sm border border-line px-2 text-xs text-fg outline-none hover:bg-elevated focus-visible:border-accent';
</script>

<template>
  <DialogRoot
    :open="search.isOpen"
    @update:open="(open: boolean) => !open && search.close()"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-(--layer-dialog) bg-bg/50" />
      <DialogContent
        class="fixed top-16 left-1/2 z-(--layer-dialog) flex max-h-160 w-200 -translate-x-1/2 flex-col overflow-hidden rounded-lg border border-line bg-overlay shadow-overlay outline-none"
        aria-describedby=""
      >
        <DialogTitle class="sr-only">
          Search
        </DialogTitle>
        <ListboxRoot
          v-model="chosen"
          class="flex min-h-0 flex-1 flex-col"
          highlight-on-hover
          @update:model-value="onChosen"
        >
          <div class="flex items-center gap-2 border-b border-line px-3">
            <ListboxFilter
              v-model="search.query"
              auto-focus
              :placeholder="contents ? 'Search file contents' : 'Search names'"
              aria-label="Search for"
              class="h-11 min-w-0 flex-1 bg-transparent text-md text-fg outline-none placeholder:text-fg-faint"
            />
            <div
              class="flex shrink-0 rounded-sm border border-line"
              role="radiogroup"
              aria-label="Match"
            >
              <button
                v-for="match in MATCHES"
                :key="match.id"
                type="button"
                role="radio"
                :aria-checked="search.filters.match === match.id"
                class="h-6 px-2 text-xs outline-none first:rounded-l-sm last:rounded-r-sm focus-visible:outline-1 focus-visible:outline-accent"
                :class="search.filters.match === match.id ? 'bg-elevated text-fg' : 'text-fg-muted hover:text-fg'"
                @click="set({ match: match.id })"
              >
                {{ match.label }}
              </button>
            </div>
            <button
              v-if="search.state === 'searching'"
              type="button"
              :class="control"
              @click="search.stop()"
            >
              Stop
            </button>
          </div>
          <div class="flex flex-wrap items-center gap-2 border-b border-line px-3 py-1.5">
            <DropdownMenuRoot>
              <DropdownMenuTrigger :class="control">
                Filters ▾
              </DropdownMenuTrigger>
              <DropdownMenuPortal>
                <DropdownMenuContent
                  align="start"
                  :side-offset="4"
                  class="z-(--layer-popover) max-h-120 min-w-60 overflow-y-auto rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
                >
                  <DropdownMenuLabel class="px-2 py-1 text-xs font-semibold text-fg-muted">
                    Where
                  </DropdownMenuLabel>
                  <DropdownMenuRadioGroup
                    :model-value="search.filters.root"
                    @update:model-value="(root: unknown) => set({ root: root as SearchFilters['root'] })"
                  >
                    <DropdownMenuRadioItem
                      value="folder"
                      :class="item"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        •
                      </DropdownMenuItemIndicator>This folder
                    </DropdownMenuRadioItem>
                    <DropdownMenuRadioItem
                      value="home"
                      :class="item"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        •
                      </DropdownMenuItemIndicator>The home folder
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                  <DropdownMenuCheckboxItem
                    :model-value="search.filters.deep"
                    :class="item"
                    @update:model-value="(deep: boolean) => set({ deep })"
                  >
                    <DropdownMenuItemIndicator class="w-3">
                      ✓
                    </DropdownMenuItemIndicator>Include subfolders
                  </DropdownMenuCheckboxItem>
                  <DropdownMenuSeparator class="my-1 h-px bg-line" />
                  <DropdownMenuLabel class="px-2 py-1 text-xs font-semibold text-fg-muted">
                    Kind
                  </DropdownMenuLabel>
                  <DropdownMenuRadioGroup
                    :model-value="search.filters.kind"
                    @update:model-value="(kind: unknown) => set({ kind: kind as SearchFilters['kind'] })"
                  >
                    <DropdownMenuRadioItem
                      v-for="[value, label] in [['any', 'Anything'], ['files', 'Files'], ['folders', 'Folders']]"
                      :key="value"
                      :value="value ?? ''"
                      :class="item"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        •
                      </DropdownMenuItemIndicator>{{ label }}
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                  <DropdownMenuSeparator class="my-1 h-px bg-line" />
                  <DropdownMenuLabel class="px-2 py-1 text-xs font-semibold text-fg-muted">
                    Changed
                  </DropdownMenuLabel>
                  <DropdownMenuRadioGroup
                    :model-value="search.filters.age"
                    @update:model-value="(age: unknown) => set({ age: age as SearchFilters['age'] })"
                  >
                    <DropdownMenuRadioItem
                      v-for="[value, label] in [['any', 'Any time'], ['today', 'Today'], ['week', 'In the last 7 days'], ['month', 'In the last 30 days'], ['year', 'In the last year']]"
                      :key="value"
                      :value="value ?? ''"
                      :class="item"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        •
                      </DropdownMenuItemIndicator>{{ label }}
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                  <DropdownMenuSeparator class="my-1 h-px bg-line" />
                  <DropdownMenuLabel class="px-2 py-1 text-xs font-semibold text-fg-muted">
                    Size
                  </DropdownMenuLabel>
                  <DropdownMenuRadioGroup
                    :model-value="search.filters.size"
                    @update:model-value="(size: unknown) => set({ size: size as SearchFilters['size'] })"
                  >
                    <DropdownMenuRadioItem
                      v-for="[value, label] in [['any', 'Any size'], ['small', 'Under 1 MB'], ['medium', '1–100 MB'], ['large', '100 MB–1 GB'], ['huge', '1 GB and over']]"
                      :key="value"
                      :value="value ?? ''"
                      :class="item"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        •
                      </DropdownMenuItemIndicator>{{ label }}
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                  <DropdownMenuSeparator class="my-1 h-px bg-line" />
                  <DropdownMenuCheckboxItem
                    :model-value="search.filters.hidden"
                    :class="item"
                    @update:model-value="(hidden: boolean) => set({ hidden })"
                  >
                    <DropdownMenuItemIndicator class="w-3">
                      ✓
                    </DropdownMenuItemIndicator>Hidden files
                  </DropdownMenuCheckboxItem>
                  <template v-if="search.isLocal">
                    <DropdownMenuCheckboxItem
                      :model-value="search.filters.respectIgnore"
                      :class="item"
                      @update:model-value="(respectIgnore: boolean) => set({ respectIgnore })"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        ✓
                      </DropdownMenuItemIndicator>Skip ignored files (.gitignore)
                    </DropdownMenuCheckboxItem>
                    <DropdownMenuCheckboxItem
                      :model-value="search.filters.followSymlinks"
                      :class="item"
                      @update:model-value="(followSymlinks: boolean) => set({ followSymlinks })"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        ✓
                      </DropdownMenuItemIndicator>Follow links
                    </DropdownMenuCheckboxItem>
                  </template>
                  <template v-if="contents">
                    <DropdownMenuSeparator class="my-1 h-px bg-line" />
                    <DropdownMenuLabel class="px-2 py-1 text-xs font-semibold text-fg-muted">
                      Contents
                    </DropdownMenuLabel>
                    <DropdownMenuCheckboxItem
                      :model-value="search.filters.caseSensitive"
                      :class="item"
                      @update:model-value="(caseSensitive: boolean) => set({ caseSensitive })"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        ✓
                      </DropdownMenuItemIndicator>Match case
                    </DropdownMenuCheckboxItem>
                    <DropdownMenuCheckboxItem
                      :model-value="search.filters.regex"
                      :class="item"
                      @update:model-value="(regex: boolean) => set({ regex })"
                    >
                      <DropdownMenuItemIndicator class="w-3">
                        ✓
                      </DropdownMenuItemIndicator>Regular expression
                    </DropdownMenuCheckboxItem>
                    <DropdownMenuRadioGroup
                      :model-value="String(search.filters.contentLimit)"
                      @update:model-value="(limit: unknown) => set({ contentLimit: Number(limit) as SearchFilters['contentLimit'] })"
                    >
                      <DropdownMenuRadioItem
                        v-for="limit in ['4', '24', '100']"
                        :key="limit"
                        :value="limit"
                        :class="item"
                      >
                        <DropdownMenuItemIndicator class="w-3">
                          •
                        </DropdownMenuItemIndicator>Files up to {{ limit }} MB
                      </DropdownMenuRadioItem>
                    </DropdownMenuRadioGroup>
                  </template>
                </DropdownMenuContent>
              </DropdownMenuPortal>
            </DropdownMenuRoot>
            <input
              v-model="extensionsText"
              type="text"
              placeholder="Extensions: jpg png"
              aria-label="Only these extensions"
              spellcheck="false"
              class="h-6 w-44 rounded-sm border border-line bg-bg px-2 text-xs text-fg outline-none placeholder:text-fg-faint focus:border-accent"
              @change="applyExtensions"
              @keydown.enter.stop.prevent="applyExtensions"
            >
            <button
              v-for="chip in chips"
              :key="chip.id"
              type="button"
              class="h-6 rounded-full border border-line bg-elevated px-2 text-xs text-fg outline-none hover:border-line-strong focus-visible:border-accent"
              :aria-label="`Remove the filter: ${chip.label}`"
              @click="search.setFilters(chip.cleared)"
            >
              {{ chip.label }} ×
            </button>
          </div>
          <ListboxContent class="min-h-0 flex-1 overflow-y-auto p-1">
            <ListboxItem
              v-for="hit in search.results"
              :key="hit.path"
              :value="hit.path"
              class="flex flex-col gap-0.5 rounded-sm px-2 py-1 text-sm text-fg outline-none data-highlighted:bg-selection"
            >
              <span class="flex min-w-0 items-center gap-2">
                <span
                  class="size-2 shrink-0 rounded-sm"
                  :class="hit.kind === 'directory' ? 'bg-info' : 'bg-fg-faint'"
                  aria-hidden="true"
                />
                <span
                  class="min-w-0 truncate whitespace-pre"
                  :title="formatName(hit.name)"
                >
                  <span
                    v-for="(run, index) in highlightRuns(hit.name, hit.matchIndices)"
                    :key="index"
                    :class="run.hit ? 'font-semibold text-accent' : ''"
                  >{{ run.text }}</span>
                </span>
                <span class="ml-auto shrink-0 text-xs text-fg-faint">{{ hitDetail(hit) }}</span>
              </span>
              <span class="truncate pl-4 text-xs text-fg-faint">{{ formatPath(hit.parentPath) }}</span>
              <span
                v-if="hit.lineText !== undefined"
                class="truncate pl-4 font-mono text-xs text-fg-muted"
              >
                <span class="text-fg-faint">{{ hit.lineNumber }}: </span>
                <span
                  v-for="(run, index) in snippetRuns(hit.lineText, hit.matchStart, hit.matchEnd)"
                  :key="index"
                  :class="run.hit ? 'rounded-sm bg-elevated text-accent' : ''"
                >{{ run.text }}</span>
              </span>
            </ListboxItem>
          </ListboxContent>
        </ListboxRoot>
        <p
          class="shrink-0 truncate border-t border-line px-3 py-1 text-xs"
          :class="search.state === 'failed' ? 'text-danger' : 'text-fg-muted'"
          role="status"
        >
          {{ status }}
        </p>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
