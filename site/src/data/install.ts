// Every command and snippet the site shows, in one place, so the Home page, the
// Install page and the docs can't drift apart. All of it comes from Phyle's facts.
// Typed with plain ASCII: a code block refuses curly quotes and dashes at build time.

import { latest } from './changelog';

// Follow the release branch for upgradable installs. Try the exact published tag.
export const FLAKE = 'github:Justin-Arnold/phyle/main';
const PREVIEW_FLAKE = 'git+https://github.com/Justin-Arnold/phyle?ref=dev';
export const previewGuide = '/docs/preview/install/#try-preview';
export const previewInstallGuide = '/docs/preview/install/#install-preview';

export const cmd = {
	install: `nix profile add ${FLAKE}`,
	installOlderNix: `nix profile install ${FLAKE}`,
	upgrade: 'nix profile upgrade phyle',
	remove: 'nix profile remove phyle',
	tryIt: `nix run github:Justin-Arnold/phyle/v${latest.version}`,
	installFlakesOff: `nix --extra-experimental-features 'nix-command flakes' profile add ${FLAKE}`,
	flakeUpdate: 'nix flake update phyle',
	run: 'phyle',
	tryPreview: `XDG_DATA_HOME="$HOME/.local/share/phyle-preview" nix run --refresh '${PREVIEW_FLAKE}'`,
	installPreview: `nix profile add --refresh '${PREVIEW_FLAKE}'`,
	upgradePreview: 'nix profile upgrade --refresh phyle',
	flakeUpdatePreview: 'nix flake update --refresh phyle',
	folderDefault: 'xdg-mime query default inode/directory',
	setFolderDefault: 'xdg-mime default Phyle.desktop inode/directory',
	devShell: 'nix develop',
	devBuild: 'npm ci\nnpm run tauri dev',
};

export const snippet = {
	nixConf: 'experimental-features = nix-command flakes',

	previewInputUrl: `url = "${PREVIEW_FLAKE}";`,

	flakeInput: `inputs.phyle = {
  url = "${FLAKE}";
  inputs.nixpkgs.follows = "nixpkgs";
};`,

	nixosPackage: `environment.systemPackages = [
  inputs.phyle.packages.\${pkgs.stdenv.hostPlatform.system}.default
];`,

	homeManager: `home.packages = [
  inputs.phyle.packages.\${pkgs.stdenv.hostPlatform.system}.default
];`,

	nixosDefault: `# make Phyle the default file manager
xdg.mime.defaultApplications."inode/directory" = "Phyle.desktop";`,

	nixosFirewall: `# the Network section finds servers by mDNS; the firewall drops the replies without this
networking.firewall.allowedUDPPorts = [ 5353 ];`,
};

/** Packages that start with 1.0. None exists yet, so none has a command. */
export const comingPackages = [
	{ distro: 'Debian and Ubuntu', pkg: 'a .deb' },
	{ distro: 'Fedora', pkg: 'an .rpm' },
	{ distro: 'Arch', pkg: 'phyle-bin on the AUR' },
	{ distro: 'Any distribution', pkg: 'an AppImage' },
];
