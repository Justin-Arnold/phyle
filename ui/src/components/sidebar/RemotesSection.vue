<script setup vapor lang="ts">
import { computed } from 'vue';
import type { RemoteStatus } from '@/model/remoteHealth';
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

/** The icon's colour shows trouble only: a remote that needs a login, or one that can't connect. */
const TONES: Partial<Record<RemoteStatus, string>> = {
  authRequired: 'text-warning',
  error: 'text-danger',
};

const WORDS: Record<RemoteStatus, string> = {
  connected: 'Connected',
  idle: 'Idle',
  checking: 'Checking…',
  authRequired: 'Needs login',
  error: 'Can’t connect',
  unknown: 'Not checked yet',
};
</script>

<template>
  <SidebarSection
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
      :detail="remote.status === 'authRequired' || remote.status === 'error' || remote.status === 'checking' ? WORDS[remote.status] : ''"
      :current="here !== '' && isSameOrInside(here, remote.drive.path)"
      :hint="[remote.drive.detail, remote.message].filter(Boolean).join(' · ') || remote.drive.path"
      :status="WORDS[remote.status]"
      :drop-folder="remote.status === 'authRequired' || remote.status === 'error' ? undefined : remote.drive.path"
      @activate="(inNewTab: boolean) => workspace.openHere(remote.drive.path, inNewTab)"
    />
  </SidebarSection>
</template>
