<script setup vapor lang="ts">
import { computed } from 'vue';
import type { RemoteStatus } from '@/api/bindings';
import { isSameOrInside } from '@/model/paths';
import { useDrives } from '@/stores/drives';
import { usePane } from '@/stores/pane';
import { useRemoteDialog } from '@/stores/remoteDialog';
import { useWorkspace } from '@/stores/workspace';
import SidebarRow from './SidebarRow.vue';
import SidebarSection from './SidebarSection.vue';

const drives = useDrives();
const workspace = useWorkspace();
const remoteDialog = useRemoteDialog();
const here = computed(() => usePane(workspace.activePane).location);

/**
 * The icon's colour shows trouble only: a remote that waits for the user, one
 * that's out of reach (dimmed), or one that fails.
 */
const TONES: Partial<Record<RemoteStatus, string>> = {
  authRequired: 'text-warning',
  untrusted: 'text-warning',
  offline: 'text-fg-faint',
  error: 'text-danger',
};

/** Statuses said beside the remote's name. */
const SAID: ReadonlySet<RemoteStatus> = new Set(['authRequired', 'untrusted', 'offline', 'error', 'checking']);

/** Statuses that can't take dropped items. */
const CLOSED: ReadonlySet<RemoteStatus> = new Set(['authRequired', 'untrusted', 'offline', 'error']);

const WORDS: Record<RemoteStatus, string> = {
  connected: 'Connected',
  idle: 'Idle',
  checking: 'Checking…',
  offline: 'Offline',
  authRequired: 'Needs login',
  untrusted: 'Server key not trusted',
  error: 'Can’t connect',
  unknown: 'Not checked yet',
};
</script>

<template>
  <SidebarSection
    section-id="remotes"
    title="Remote Storage"
    action-icon="plus"
    action-label="Connect to server"
    @action="remoteDialog.open()"
  >
    <p
      v-if="drives.remotes.length === 0"
      class="py-1 pr-2 pl-8 text-xs text-fg-faint"
    >
      No saved remotes
    </p>
    <SidebarRow
      v-for="remote in drives.remotes"
      :key="remote.id"
      kind="remote"
      :item-id="remote.id"
      :label="remote.drive.name"
      icon="server"
      :tone="TONES[remote.status]"
      :detail="SAID.has(remote.status) ? WORDS[remote.status] : ''"
      :current="here !== '' && isSameOrInside(here, remote.drive.path)"
      :hint="[remote.drive.detail, remote.message].filter(Boolean).join(' · ') || remote.drive.path"
      :status="WORDS[remote.status]"
      :drop-folder="CLOSED.has(remote.status) ? undefined : remote.drive.path"
      @activate="(inNewTab: boolean) => drives.openRemote(remote, inNewTab)"
    />
  </SidebarSection>
</template>
