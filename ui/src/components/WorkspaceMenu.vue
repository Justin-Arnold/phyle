<script setup vapor lang="ts">
import { computed } from 'vue';
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from 'reka-ui/vapor';
import { useSession } from '@/stores/session';
import { useWorkspace } from '@/stores/workspace';

const session = useSession();
const workspace = useWorkspace();

/** The workspace the menu acts on: the one last opened or saved, even after the panes changed. */
const active = computed(() => session.workspaces.find((each) => each.id === session.lastWorkspace) ?? null);
const changed = computed(() => active.value !== null && session.activeWorkspace !== active.value.id);

/** What the picked item does, run once the menu has closed so a dialog it opens keeps focus. */
let afterMenu: (() => void) | null = null;

function onCloseAutoFocus(event: Event): void {
  const action = afterMenu;
  afterMenu = null;
  if (action) {
    event.preventDefault();
    requestAnimationFrame(action);
  }
}

function later(action: () => void): void {
  afterMenu = action;
}

function apply(id: string): void {
  later(() => {
    session.applyWorkspace(id);
    workspace.focusPane(workspace.activePane);
  });
}

const item = 'flex h-7 items-center gap-2 rounded-sm px-2 outline-none data-highlighted:bg-selection';
</script>

<template>
  <DropdownMenuRoot>
    <DropdownMenuTrigger
      class="flex h-7 min-w-0 items-center gap-2 rounded-sm border border-line px-2 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent"
      :aria-label="active ? `Workspace: ${active.name}${changed ? ', changed since' : ''}` : 'Workspaces'"
    >
      <span class="min-w-0 flex-1 truncate text-left">{{ active?.name ?? 'Workspaces' }}</span>
      <span
        v-if="changed"
        class="shrink-0 text-xs text-fg-faint"
      >(changed)</span>
      <span
        class="text-fg-faint"
        aria-hidden="true"
      >▾</span>
    </DropdownMenuTrigger>
    <DropdownMenuPortal>
      <DropdownMenuContent
        align="start"
        :side-offset="4"
        class="z-(--layer-popover) max-h-96 min-w-56 overflow-y-auto rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none"
        @close-auto-focus="onCloseAutoFocus"
      >
        <DropdownMenuLabel class="px-2 py-1 text-xs font-semibold text-fg-muted">
          Workspaces
        </DropdownMenuLabel>
        <DropdownMenuItem
          v-for="each in session.workspaces"
          :key="each.id"
          :class="item"
          @select="apply(each.id)"
        >
          <span class="min-w-0 flex-1 truncate">{{ each.name }}</span>
          <span
            v-if="each.id === session.activeWorkspace"
            class="text-xs text-fg-muted"
          >Open</span>
        </DropdownMenuItem>
        <p
          v-if="session.workspaces.length === 0"
          class="px-2 py-1 text-fg-faint"
        >
          None saved yet
        </p>
        <DropdownMenuSeparator class="my-1 h-px bg-line" />
        <DropdownMenuItem
          :class="item"
          @select="later(() => session.saveWorkspace())"
        >
          Save as new workspace…
        </DropdownMenuItem>
        <template v-if="active">
          <DropdownMenuItem
            :class="item"
            @select="later(() => session.updateWorkspace(active?.id ?? ''))"
          >
            Update “{{ active.name }}” from the panes
          </DropdownMenuItem>
          <DropdownMenuItem
            :class="item"
            @select="later(() => session.renameWorkspace(active?.id ?? ''))"
          >
            Rename “{{ active.name }}”…
          </DropdownMenuItem>
          <DropdownMenuItem
            :class="item"
            @select="later(() => session.deleteWorkspace(active?.id ?? ''))"
          >
            Delete “{{ active.name }}”…
          </DropdownMenuItem>
        </template>
      </DropdownMenuContent>
    </DropdownMenuPortal>
  </DropdownMenuRoot>
</template>
