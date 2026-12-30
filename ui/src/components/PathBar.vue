<script setup vapor lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, useTemplateRef, watch } from 'vue';
import { formatName } from '@/model/format';
import { ICONS, trailIcon } from '@/model/icons';
import { typedPath } from '@/model/pathInput';
import { breadcrumbs, type Crumb } from '@/model/paths';
import { tagFill } from '@/model/tags';
import LucideIcon from './LucideIcon.vue';

const props = defineProps<{
  /** The folder the pane shows, as a location string. */
  location: string;
  /** Tag colours by path, for the crumbs of tagged folders. */
  tags?: ReadonlyMap<string, string>;
  /** The home folder; crumbs inside it start at its name. */
  home: string;
  /** Whether this bar's pane is the active one. The text dims when it isn't. */
  active: boolean;
  /** Counts requests to type a path, such as Ctrl+L: each change starts editing. */
  editRequest: number;
}>();

const emit = defineEmits<{ open: [path: string]; editing: [on: boolean] }>();

const editing = ref(false);
/** The text the field starts with. */
const draft = ref('');
const error = ref('');
/** Whether crumbs at the start are scrolled out of view. */
const clipped = ref(false);

const errorId = useId();
const field = useTemplateRef<HTMLInputElement>('field');
const trail = useTemplateRef<HTMLElement>('trail');
const crumbList = useTemplateRef<HTMLElement>('crumbList');

// A location the crumbs can't be made from still shows, as a single crumb.
const crumbs = computed((): Crumb[] => {
  const found = breadcrumbs(props.location, props.home);
  return found.length > 0 || props.location === '' ? found : [{ label: props.location, path: props.location }];
});
const lastIndex = computed(() => crumbs.value.length - 1);
/** Where the trail starts: home, the disk, a remote or an archive. */
const icon = computed(() => trailIcon(props.location, props.home));

/** An ancestor opens its folder; the current folder starts editing, to type a path. */
function onCrumbClick(index: number, crumb: Crumb): void {
  if (index === lastIndex.value) {
    void startEditing();
  } else {
    emit('open', crumb.path);
  }
}

function crumbClass(index: number): string {
  if (index === lastIndex.value) {
    return props.active ? 'font-medium text-fg' : 'font-medium text-fg-muted';
  }
  return props.active ? 'text-fg-muted hover:text-fg' : 'text-fg-faint hover:text-fg-muted';
}

/** Scrolls the trail so its end, the current folder, is in view. */
function showEnd(): void {
  const element = trail.value;
  if (element) {
    element.scrollLeft = element.scrollWidth;
    clipped.value = element.scrollLeft > 0;
  }
}

function onTrailScroll(): void {
  clipped.value = (trail.value?.scrollLeft ?? 0) > 0;
}

// Tabbing to a crumb out of view scrolls it in; leaving the crumbs scrolls back.
function onTrailFocusOut(event: FocusEvent): void {
  if (!(event.relatedTarget instanceof Node && trail.value?.contains(event.relatedTarget))) {
    showEnd();
  }
}

// A click between or beside the crumbs, rather than on one, starts editing.
function onTrailClick(event: MouseEvent): void {
  if (!(event.target instanceof Element && event.target.closest('button'))) {
    void startEditing();
  }
}

async function startEditing(): Promise<void> {
  if (!editing.value) {
    draft.value = props.location;
    error.value = '';
    editing.value = true;
    emit('editing', true);
  }
  await nextTick();
  field.value?.focus();
  field.value?.select();
}

function stopEditing(): void {
  if (!editing.value) {
    return;
  }
  editing.value = false;
  error.value = '';
  emit('editing', false);
}

function submit(text: string): void {
  const result = typedPath(text, { home: props.home, current: props.location });
  if (result.ok) {
    emit('open', result.path);
    stopEditing();
  } else {
    error.value = result.reason;
  }
}

function onFieldKeydown(event: KeyboardEvent): void {
  if (event.isComposing) {
    return;
  }
  if (event.key === 'Enter') {
    event.preventDefault();
    submit((event.target as HTMLInputElement).value);
  } else if (event.key === 'Escape') {
    event.preventDefault();
    stopEditing();
  }
}

function onFieldBlur(event: FocusEvent): void {
  // Switching to another window blurs the field too, but it keeps its focus
  // for when the window comes back, so editing goes on.
  if (document.activeElement !== event.target) {
    stopEditing();
  }
}

watch(
  () => props.editRequest,
  () => void startEditing(),
);

// The trail's end stays in view as the pane is resized and the crumbs change.
let resize: ResizeObserver | null = null;

onMounted(() => {
  resize = new ResizeObserver(showEnd);
  for (const element of [trail.value, crumbList.value]) {
    if (element) {
      resize.observe(element);
    }
  }
});

onBeforeUnmount(() => resize?.disconnect());
</script>

<template>
  <div class="relative flex min-w-0 items-center gap-1">
    <LucideIcon
      :icon="ICONS[icon]"
      class="mx-1"
      :class="active ? 'text-fg-muted' : 'text-fg-faint'"
      :data-icon="icon"
    />
    <div
      class="relative flex h-7 min-w-0 flex-1 items-center rounded-sm text-sm"
      :class="editing ? 'bg-surface outline-1 outline-accent' : ''"
    >
      <input
        v-if="editing"
        ref="field"
        type="text"
        aria-label="Path"
        spellcheck="false"
        autocomplete="off"
        :value="draft"
        :aria-invalid="error ? 'true' : undefined"
        :aria-describedby="error ? errorId : undefined"
        class="h-full min-w-0 flex-1 bg-transparent px-2 text-fg outline-none"
        @keydown="onFieldKeydown"
        @input="error = ''"
        @blur="onFieldBlur"
      >
      <nav
        v-show="!editing"
        ref="trail"
        aria-label="Path"
        class="flex h-full min-w-0 flex-1 cursor-text items-center overflow-hidden px-1"
        @click="onTrailClick"
        @scroll.passive="onTrailScroll"
        @focusout="onTrailFocusOut"
      >
        <ol
          ref="crumbList"
          class="flex shrink-0 items-center"
        >
          <li
            v-for="(crumb, index) in crumbs"
            :key="crumb.path"
            class="flex shrink-0 items-center"
          >
            <span
              v-if="index > 0"
              class="px-0.5 text-fg-faint select-none"
              aria-hidden="true"
            >›</span>
            <button
              type="button"
              class="h-6 max-w-60 cursor-default truncate rounded-sm px-1.5 leading-6 outline-none hover:bg-elevated focus-visible:outline-1 focus-visible:-outline-offset-1 focus-visible:outline-accent"
              :class="crumbClass(index)"
              :aria-current="index === lastIndex ? 'page' : undefined"
              :title="index === lastIndex ? 'Type a path (Ctrl+L)' : undefined"
              @click="onCrumbClick(index, crumb)"
            >
              <span
                v-if="tagFill(tags?.get(crumb.path))"
                class="mr-1 inline-block size-2 rounded-full"
                :class="tagFill(tags?.get(crumb.path))"
                aria-hidden="true"
              />{{ formatName(crumb.label) }}
            </button>
          </li>
        </ol>
      </nav>
      <span
        v-if="clipped && !editing"
        class="pointer-events-none absolute inset-y-0 left-0 w-6 rounded-l-sm bg-linear-to-r from-bg to-transparent"
        aria-hidden="true"
      />
    </div>
    <p
      v-if="editing && error"
      :id="errorId"
      role="alert"
      class="absolute top-full left-0 z-(--layer-popover) mt-1 max-w-full rounded-sm border border-line bg-overlay px-2 py-1 text-xs text-danger shadow-overlay"
    >
      {{ error }}
    </p>
  </div>
</template>
