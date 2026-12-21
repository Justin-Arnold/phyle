<script setup vapor lang="ts">
import { computed, onBeforeUnmount, shallowRef, useTemplateRef, watch } from 'vue';
import type { Bookmark_Serialize } from '@/api/bindings';
import { activeDrag, holdTextSelection } from '@/interaction/drag';
import { passedDragThreshold } from '@/model/drop';
import { entryIcon, placeIcon } from '@/model/icons';
import { fullLocation, nameOf } from '@/model/paths';
import { tagText } from '@/model/tags';
import { DEFAULT_GROUP_ID, useLibrary } from '@/stores/library';
import { useSession } from '@/stores/session';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import { useSettings } from '@/stores/settings';
import { openFavorite } from './openFavorite';
import SidebarSection from './SidebarSection.vue';
import SidebarRow from './SidebarRow.vue';

const library = useLibrary();
const session = useSession();
const root = useTemplateRef<HTMLElement>('root');
const settings = useSettings();
const workspace = useWorkspace();
const here = computed(() => usePane(workspace.activePane).location);
/** The group a drag from a pane would add its items to. */
const dropGroup = computed(() => activeDrag.value?.group?.id ?? null);

/** Where a dragged favourite would go: before `beforeId` in a group, or at its end. */
interface Place {
  readonly groupId: string;
  readonly index: number;
  readonly beforeId: string | null;
}

/** A favourite pressed, and once it moves far enough, dragged to a new place. */
interface Reorder {
  readonly id: string;
  readonly pointerId: number;
  readonly x: number;
  readonly y: number;
  readonly dragging: boolean;
  readonly source: string;
  readonly ctrl: boolean;
  readonly to: Place | null;
}

const reorder = shallowRef<Reorder | null>(null);

// Use the whole group for hover, including row centres that accept file transfers.
const temporary = shallowRef<string | null>(null);
const hovered = computed(() => {
  const point = reorder.value?.dragging ? reorder.value : activeDrag.value;
  if (!point) {
    return null;
  }
  const group = document.elementFromPoint(point.x, point.y)?.closest<HTMLElement>('[data-favorite-group]');
  return group && root.value?.contains(group) ? group.dataset.favoriteGroup ?? null : null;
});

watch(hovered, (group, _, onCleanup) => {
  temporary.value = null;
  if (group && session.collapsedSections.includes('group:' + group)) {
    const timer = setTimeout(() => {
      temporary.value = group;
    }, 450);
    onCleanup(() => clearTimeout(timer));
  }
});

function cancelDrag(): void {
  reorder.value = null;
  temporary.value = null;
  if (hovered.value) {
    activeDrag.value = null;
  }
}

watch(() => session.sidebarWorkspace?.id, cancelDrag);

const dragLabel = computed(() => {
  const drag = reorder.value;
  if (!drag?.dragging || !drag.to) {
    return '';
  }
  const target = drag.to.groupId;
  if (drag.source === target) {
    return 'Reorder shortcut';
  }
  const path = library.favorites.find((row) => row.id === drag.id)?.path;
  if (path && library.shortcutAt(target, path, workspace.home)) {
    return 'Already saved here';
  }
  return drag.ctrl ? 'Copy shortcut' : 'Move shortcut';
});

/** The place under a point, counted in its group without the dragged favourite. */
function placeAt(x: number, y: number, draggedId: string): Place | null {
  const element = document.elementFromPoint(x, y);
  const groupElement = element?.closest<HTMLElement>('[data-favorite-group]');
  const groupId = groupElement?.dataset.favoriteGroup;
  if (!groupId) {
    return null;
  }
  const others = (library.grouped.find((each) => each.group.id === groupId)?.favorites ?? []).filter(
    (favorite) => favorite.id !== draggedId,
  );
  const row = element?.closest<HTMLElement>('[data-favorite-id]');
  const overId = row?.dataset.favoriteId;
  if (row && overId && overId !== draggedId) {
    const box = row.getBoundingClientRect();
    const index = others.findIndex((favorite) => favorite.id === overId) + (y > box.top + box.height / 2 ? 1 : 0);
    return { groupId, index, beforeId: others[index]?.id ?? null };
  }
  if (overId === draggedId) {
    return null;
  }
  return { groupId, index: others.length, beforeId: null };
}

function onPointerDown(event: PointerEvent, favorite: Bookmark_Serialize): void {
  if (event.button === 0) {
    reorder.value = {
      id: favorite.id, source: favorite.groupId, pointerId: event.pointerId,
      x: event.clientX, y: event.clientY, ctrl: event.ctrlKey, dragging: false, to: null,
    };
    holdTextSelection();
  }
}

function onPointerMove(event: PointerEvent): void {
  const pressed = reorder.value;
  if (!pressed || event.pointerId !== pressed.pointerId) {
    return;
  }
  if (!pressed.dragging) {
    if (!passedDragThreshold(pressed.x, pressed.y, event.clientX, event.clientY)) {
      return;
    }
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }
  reorder.value = {
    ...pressed, dragging: true, x: event.clientX, y: event.clientY, ctrl: event.ctrlKey,
    to: placeAt(event.clientX, event.clientY, pressed.id),
  };
}

function onPointerUp(event: PointerEvent): void {
  const pressed = reorder.value;
  if (!pressed || event.pointerId !== pressed.pointerId) {
    return;
  }
  const to = pressed.dragging ? placeAt(event.clientX, event.clientY, pressed.id) : null;
  reorder.value = null;
  if (to) {
    if (event.ctrlKey && pressed.source !== to.groupId) {
      void library.copyFavorite(pressed.id, to.groupId, to.index);
    } else {
      void library.moveFavorite(pressed.id, to.groupId, to.index);
    }
  }
}

function onDragKey(event: KeyboardEvent): void {
  if (event.key === 'Escape' && (reorder.value?.dragging || hovered.value)) {
    event.preventDefault();
    cancelDrag();
  } else if (event.key === 'Control' && reorder.value?.dragging) {
    reorder.value = { ...reorder.value, ctrl: event.ctrlKey };
  }
}
window.addEventListener('keydown', onDragKey);
window.addEventListener('keyup', onDragKey);
onBeforeUnmount(() => {
  cancelDrag();
  window.removeEventListener('keydown', onDragKey);
  window.removeEventListener('keyup', onDragKey);
});

function open(favorite: Bookmark_Serialize, inNewTab: boolean): void {
  openFavorite(favorite, inNewTab ? 'new-tab' : 'default');
}

/** Whether the insertion line shows above a favourite, or at the end of a group (`beforeId` null). */
function markerAt(groupId: string, beforeId: string | null): boolean {
  const to = reorder.value?.dragging ? reorder.value.to : null;
  const group = activeDrag.value?.group;
  return to ? to.groupId === groupId && to.beforeId === beforeId : group?.id === groupId && group.beforeId === beforeId;
}
</script>

<template>
  <div
    ref="root"
    class="flex flex-col gap-5"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="cancelDrag"
  >
    <SidebarSection
      v-for="{ group, favorites } in library.grouped"
      :key="group.id"
      :title="group.name"
      :section-id="'group:' + group.id"
      :group-id="group.id"
      :temporary="temporary === group.id"
      :action-icon="group.id === DEFAULT_GROUP_ID ? 'plus' : undefined"
      action-label="New group"
      :class="dropGroup === group.id || reorder?.to?.groupId === group.id ? 'rounded-sm bg-bg-subtle outline-2 -outline-offset-2 outline-accent' : ''"
      :data-favorite-group="group.id"
      :data-group-name="group.name"
      @action="library.addGroup()"
    >
      <template
        v-for="favorite in favorites"
        :key="favorite.id"
      >
        <div
          v-if="markerAt(group.id, favorite.id)"
          class="pointer-events-none mx-2 -my-px h-px bg-accent outline-1 outline-accent"
          aria-hidden="true"
        />
        <SidebarRow
          kind="favorite"
          :item-id="favorite.id"
          :data-favorite-id="favorite.id"
          :label="favorite.name || favorite.path"
          :icon="favorite.isFile ? entryIcon({ name: nameOf(favorite.path), kind: 'file' }) : placeIcon(favorite.path, workspace.home)"
          :detail="favorite.isFile && settings.settings.showFavoriteFileLabel ? 'File' : undefined"
          :status="favorite.isFile && !settings.settings.showFavoriteFileLabel ? 'File' : undefined"
          :tone="tagText(library.tagOf(fullLocation(favorite.path, workspace.home))) ?? undefined"
          :current="!favorite.isFile && here === fullLocation(favorite.path, workspace.home)"
          :hint="favorite.path"
          :drop-folder="favorite.isFile ? undefined : fullLocation(favorite.path, workspace.home)"
          :class="reorder?.dragging && reorder.id === favorite.id ? 'opacity-50' : ''"
          @pointerdown="(event: PointerEvent) => onPointerDown(event, favorite)"
          @activate="(inNewTab: boolean) => open(favorite, inNewTab)"
        />
      </template>
      <div
        v-if="markerAt(group.id, null)"
        class="pointer-events-none mx-2 -my-px h-px bg-accent outline-1 outline-accent"
        aria-hidden="true"
      />
      <p
        v-if="favorites.length === 0"
        class="py-1 pr-2 pl-8 text-xs text-fg-faint"
      >
        Drop files and folders here
      </p>
    </SidebarSection>
    <div
      v-if="reorder && dragLabel"
      class="pointer-events-none fixed top-0 left-0 z-(--layer-popover) rounded-md border border-line bg-overlay px-2 py-1 text-sm text-fg shadow-overlay"
      :style="{ transform: 'translate(' + (reorder.x + 14) + 'px, ' + (reorder.y + 14) + 'px)' }"
    >
      {{ dragLabel }}
    </div>
  </div>
</template>
