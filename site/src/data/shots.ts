import panes from '../../assets/panes.png';
import remote from '../../assets/remote.png';
import transfers from '../../assets/transfers.png';
import compare from '../../assets/compare.png';
import preview from '../../assets/preview.png';

export const shots = {
	panes: {
		src: panes,
		alt: 'Phyle with two local panes. On the left, a Projects folder in list view with a Podcast season 2 folder opened in place, two audio files selected and colour tags on some rows, under three tabs. On the right, a folder of holiday photos shown as a grid of thumbnails.',
	},
	remote: {
		src: remote,
		alt: 'Phyle with twelve photos selected in a local folder on the left, and a home NAS connected over SFTP on the right with its Family Photos folder open in place. The sidebar lists two saved remotes: the NAS and an S3 bucket.',
	},
	transfers: {
		src: transfers,
		alt: 'The Work tab of Phyle’s preview panel showing the transfer queue: drone videos copying to a home NAS with a progress bar, speed and time left, and three more jobs queued: podcast audio to the NAS, renders from an S3 bucket to the NAS, and a video to a USB drive.',
	},
	compare: {
		src: compare,
		alt: 'Phyle’s Compare Folders window comparing a thesis folder on the laptop with its older copy on a USB drive. Rows show every status (only left, only right, left newer, right newer, differs) with filter chips above and a Sync button.',
	},
	preview: {
		src: preview,
		alt: 'Phyle previewing a photo stored on a NAS in the Info tab, with its dimensions and remote path, next to a code project with its src folder open in place.',
	},
} as const;

export type ShotKey = keyof typeof shots;
