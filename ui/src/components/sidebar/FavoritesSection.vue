<script setup vapor lang="ts">
import { computed, onBeforeUnmount, shallowRef } from 'vue';
import type { Bookmark_Serialize } from '@/api/bindings';
import { activeDrag, holdTextSelection } from '@/interaction/drag';
import { passedDragThreshold } from '@/model/drop';
import { entryIcon, ICONS, placeIcon } from '@/model/icons';
import { fullLocation, nameOf } from '@/model/paths';
import { tagText } from '@/model/tags';
import { useLibrary } from '@/stores/library';
import { usePane } from '@/stores/pane';
import { useWorkspace } from '@/stores/workspace';
import { useSettings } from '@/stores/settings';
import { openFavorite } from './openFavorite';
import IconButton from '../IconButton.vue';
import SidebarRow from './SidebarRow.vue';

const library = useLibrary();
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
  readonly to: Place | null;
}

const reorder = shallowRef<Reorder | null>(null);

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
    reorder.value = { id: favorite.id, pointerId: event.pointerId, x: event.clientX, y: event.clientY, dragging: false, to: null };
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
  reorder.value = { ...pressed, dragging: true, to: placeAt(event.clientX, event.clientY, pressed.id) };
}

function onPointerUp(event: PointerEvent): void {
  const pressed = reorder.value;
  if (!pressed || event.pointerId !== pressed.pointerId) {
    return;
  }
  reorder.value = null;
  if (pressed.dragging && pressed.to) {
    void library.moveFavorite(pressed.id, pressed.to.groupId, pressed.to.index);
  }
}

// Escape ends a reorder without moving anything.
function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && reorder.value?.dragging) {
    event.preventDefault();
    reorder.value = null;
  }
}
window.addEventListener('keydown', onKeydown);
onBeforeUnmount(() => window.removeEventListener('keydown', onKeydown));

function open(favorite: Bookmark_Serialize, inNewTab: boolean): void {
  openFavorite(favorite, inNewTab ? 'new-tab' : 'default');
}

/** Whether the insertion line shows above a favourite, or at the end of a group (`beforeId` null). */
function markerAt(groupId: string, beforeId: string | null): boolean {
  const to = reorder.value?.dragging ? reorder.value.to : null;
  return to !== null && to.groupId === groupId && to.beforeId === beforeId;
}
</script>

<template>
  <div
    class="flex flex-col gap-5"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="reorder = null"
  >
    <section
      v-for="({ group, favorites }, position) in library.grouped"
      :key="group.id"
      class="group/section flex flex-col gap-px rounded-sm"
      :class="dropGroup === group.id ? 'bg-bg-subtle outline-2 -outline-offset-2 outline-accent' : ''"
      :aria-label="group.name"
      :data-favorite-group="group.id"
      :data-group-name="group.name"
    >
      <header
        class="flex h-7 items-center pl-2 text-xs font-medium text-fg-faint"
        data-sidebar-item="group"
        :data-item-id="group.id"
      >
        <h2
          class="min-w-0 flex-1 truncate"
          tabindex="0"
        >
          {{ group.name }}
        </h2>
        <span
          v-if="position === 0"
          class="opacity-0 group-focus-within/section:opacity-100 group-hover/section:opacity-100"
        >
          <IconButton
            :icon="ICONS.plus"
            label="New group"
            small
            @press="library.addGroup()"
          />
        </span>
      </header>
      <template
        v-for="favorite in favorites"
        :key="favorite.id"
      >
        <div
          v-if="markerAt(group.id, favorite.id)"
          class="mx-2 h-0.5 rounded-full bg-accent"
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
        class="mx-2 h-0.5 rounded-full bg-accent"
        aria-hidden="true"
      />
      <p
        v-if="favorites.length === 0"
        class="py-1 pr-2 pl-8 text-xs text-fg-faint"
      >
        Drop files and folders here
      </p>
    </section>
  </div>
</template>
