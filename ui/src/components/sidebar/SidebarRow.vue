<script setup vapor lang="ts">
import { useSurface } from '@/stores/surface';
import { computed } from 'vue';
import { activeDrag } from '@/interaction/drag';
import { ICONS, type IconName } from '@/model/icons';
import LucideIcon from '../LucideIcon.vue';
import SidebarNameEditor from './SidebarNameEditor.vue';
import type { SidebarItemKind } from './kinds';

const props = withDefaults(
  defineProps<{
    kind: SidebarItemKind;
    /** Which item: a path, a favourite's id, a device path. */
    itemId: string;
    label: string;
    icon: IconName;
    editing?: boolean;
    /** The icon's colour, a text utility, such as a tag's or a remote's trouble; the current folder's is the accent. */
    tone?: string;
    /** Short text on the right, such as "Mounting…". */
    detail?: string;
    /** Shows the row as the folder the active pane is in. */
    current?: boolean;
    /** Said by the tooltip and screen readers, such as the full path. */
    hint?: string;
    /** Spoken after the label, such as a remote's health. */
    status?: string;
    /** The folder items dragged onto the row drop into; without one, the row takes no drops. */
    dropFolder?: string;
  }>(),
  { tone: 'text-fg-muted', detail: undefined, hint: undefined, status: undefined, dropFolder: undefined },
);

/** Names this row among the sidebar's, since two rows can be the same folder. */
const dropKey = computed(() => `${props.kind}:${props.itemId}`);
/** Whether a drag in progress would drop into this row's folder. */
const dropping = computed(() => props.dropFolder !== undefined && activeDrag.value?.target?.key === dropKey.value);
const surface = useSurface();
const active = computed(() => surface.files && props.current);
const emit = defineEmits<{ activate: [inNewTab: boolean]; finish: [] }>();

function onAuxClick(event: MouseEvent): void {
  if (event.button === 1) {
    event.preventDefault();
    emit('activate', true);
  }
}
</script>

<template>
  <div
    class="group flex h-7 items-center rounded-sm"
    :class="
      dropping ? 'bg-elevated outline-2 -outline-offset-2 outline-accent' : active ? 'bg-selection' : 'hover:bg-elevated'
    "
    :data-sidebar-item="kind"
    :data-item-id="itemId"
    :data-drop-folder="dropFolder"
    :data-drop-label="dropFolder === undefined ? undefined : label"
    :data-drop-key="dropFolder === undefined ? undefined : dropKey"
  >
    <div
      v-if="editing"
      class="flex min-w-0 flex-1 items-center gap-2 pl-2"
    >
      <LucideIcon
        :icon="ICONS[icon]"
        :class="active ? 'text-accent' : tone"
      />
      <SidebarNameEditor
        kind="favorite"
        :item-id="itemId"
        :name="label"
        @finish="emit('finish')"
      />
    </div>
    <button
      v-else
      type="button"
      class="flex h-full min-w-0 flex-1 items-center gap-2 rounded-sm px-2 text-left text-base text-fg outline-none focus-visible:outline-1 focus-visible:-outline-offset-1 focus-visible:outline-accent"
      :title="hint"
      :aria-current="active ? 'location' : undefined"
      :aria-description="status"
      @click="emit('activate', false)"
      @auxclick="onAuxClick"
    >
      <LucideIcon
        :icon="ICONS[icon]"
        :class="active ? 'text-accent' : tone"
        :data-icon="icon"
      />
      <span
        class="min-w-0 flex-1 truncate"
        :class="active ? 'font-medium' : ''"
      >{{ label }}</span>
      <span
        v-if="detail"
        class="shrink-0 text-xs text-fg-faint"
      >{{ detail }}</span>
    </button>
    <slot name="end" />
  </div>
</template>
