<script setup vapor lang="ts">
import { computed } from 'vue';
import {
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuPortal,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
} from 'reka-ui/vapor';
import { DEFAULT_GROUP_ID, useLibrary } from '@/stores/library';
import { useDrives } from '@/stores/drives';
import { addedAs, useNetwork } from '@/stores/network';
import type { CreateKind } from '@/stores/creation';
import type { MenuTarget } from './kinds';

const props = defineProps<{ target: MenuTarget | null; newItems: readonly CreateKind[] }>();
const emit = defineEmits<{ run: [action: string]; closeAutoFocus: [event: Event] }>();

const library = useLibrary();
const drives = useDrives();
const network = useNetwork();

interface Item {
  readonly action: string;
  readonly label: string;
}

/** The menu's items for its target, in groups split by separators. */
const rowGroups = computed<Item[][]>(() => {
  const target = props.target;
  if (!target) {
    return [];
  }
  const open: Item[] = [
    { action: 'open', label: 'Open' },
    { action: 'new-tab', label: 'Open in new tab' },
  ];
  const copy: Item = { action: 'copy-path', label: 'Copy path' };
  switch (target.kind) {
    case 'location':
      return [open, [copy]];
    case 'device': {
      const drive = drives.devices.find((each) => (each.devicePath ?? each.path) === target.id);
      const more: Item[] = drive?.isMounted ? [copy] : [];
      if (drive?.isRemovable && drive.isMounted) {
        more.push({ action: 'eject', label: 'Eject' });
      }
      return [open, more].filter((group) => group.length > 0);
    }
    case 'favorite':
      if (library.favorites.find((item) => item.id === target.id)?.isFile) {
        return [
          [{ action: 'show', label: 'Show in containing folder' }, { action: 'open', label: 'Open in default application' }],
          [copy],
          [{ action: 'remove-favorite', label: 'Remove from favourites' }],
        ];
      }
      return [open, [copy], [{ action: 'remove-favorite', label: 'Remove from favourites' }]];
    case 'group':
      return [
        [{ action: 'new-group', label: 'New group…' }],
        ...(target.id === DEFAULT_GROUP_ID ? [] : [[{ action: 'remove-group', label: 'Remove group…' }]]),
      ];
    case 'recent':
      return [open, [copy], [{ action: 'remove-recent', label: 'Remove from recent' }]];
    case 'remote': {
      const remote = drives.remotes.find((each) => each.id === target.id);
      const connection: Item[] = [{ action: 'check', label: 'Check connection' }];
      if (remote?.status === 'untrusted') {
        connection.unshift({ action: 'trust', label: 'Trust server key…' });
      } else if (remote?.status === 'authRequired') {
        connection.unshift({ action: 'sign-in', label: 'Sign in…' });
      }
      return [open, connection, [{ action: 'edit', label: 'Edit…' }, { action: 'disconnect', label: 'Remove remote…' }]];
    }
    case 'network': {
      const server = network.servers.find((each) => each.id === target.id);
      if (!server) {
        return [];
      }
      // Each way in that isn't saved yet; a saved one opens instead.
      const connect: Item[] = server.services
        .filter((service) => service.remote === null)
        .map((service) =>
          service.kind === 'smb'
            ? { action: 'connect-smb', label: 'Connect over SMB…' }
            : { action: 'connect-sftp', label: 'Connect over SFTP…' },
        )
        .filter((each, index, all) => all.findIndex((other) => other.action === each.action) === index);
      return [addedAs(server) === null ? [] : open, connect, [{ action: 'copy-address', label: 'Copy address' }]].filter(
        (group) => group.length > 0,
      );
    }
  }
  return [];
});

const groups = computed(() => {
  const rows = rowGroups.value;
  if (!props.newItems.length || !rows.length) {
    return rows;
  }
  const create = props.newItems.map((kind) => ({
    action: `new-${kind}`,
    label: kind === 'folder' ? 'New folder…' : 'New file…',
  }));
  return [...rows.slice(0, 1), create, ...rows.slice(1)];
});

/** For a favourite: the groups it can move to. */
const otherGroups = computed(() => {
  const target = props.target;
  if (target?.kind !== 'favorite') {
    return [];
  }
  const own = library.favorites.find((favorite) => favorite.id === target.id)?.groupId;
  return library.grouped.map((each) => each.group).filter((group) => group.id !== own);
});

const item = 'flex h-7 items-center rounded-sm px-2 outline-none data-highlighted:bg-selection';
const content =
  'z-(--layer-popover) min-w-48 rounded-md border border-line bg-overlay p-1 text-sm text-fg shadow-overlay outline-none';
</script>

<template>
  <ContextMenuPortal>
    <ContextMenuContent
      :class="content"
      @close-auto-focus="(event: Event) => emit('closeAutoFocus', event)"
    >
      <template
        v-for="(group, index) in groups"
        :key="index"
      >
        <ContextMenuSeparator
          v-if="index > 0"
          class="my-1 h-px bg-line"
        />
        <ContextMenuItem
          v-for="each in group"
          :key="each.action"
          :class="item"
          @select="emit('run', each.action)"
        >
          {{ each.label }}
        </ContextMenuItem>
        <ContextMenuSub v-if="group[0]?.action === 'copy-path' && target?.kind === 'favorite'">
          <ContextMenuSubTrigger :class="[item, 'justify-between gap-6']">
            Move to group <span aria-hidden="true">›</span>
          </ContextMenuSubTrigger>
          <ContextMenuPortal>
            <ContextMenuSubContent :class="content">
              <ContextMenuItem
                v-for="other in otherGroups"
                :key="other.id"
                :class="item"
                @select="emit('run', `move-to:${other.id}`)"
              >
                {{ other.name }}
              </ContextMenuItem>
              <ContextMenuSeparator
                v-if="otherGroups.length > 0"
                class="my-1 h-px bg-line"
              />
              <ContextMenuItem
                :class="item"
                @select="emit('run', 'move-to-new')"
              >
                New group…
              </ContextMenuItem>
            </ContextMenuSubContent>
          </ContextMenuPortal>
        </ContextMenuSub>
      </template>
    </ContextMenuContent>
  </ContextMenuPortal>
</template>
