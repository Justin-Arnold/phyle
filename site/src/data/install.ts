// Every command and snippet the site shows, in one place, so the Home page, the
// Install page and the docs can't drift apart. All of it comes from Phyle's facts.
// Typed with plain ASCII: a code block refuses curly quotes and dashes at build time.

import { latest } from './changelog';

// Follow the release branch for upgradable installs. Try the exact published tag.
export const FLAKE = 'github:Justin-Arnold/phyle/main';

export const cmd = {
	install: `nix profile add ${FLAKE}`,
	installOlderNix: `nix profile install ${FLAKE}`,
	upgrade: 'nix profile upgrade phyle',
	remove: 'nix profile remove phyle',
	tryIt: `nix run github:Justin-Arnold/phyle/v${latest.version}`,
	installFlakesOff: `nix --extra-experimental-features 'nix-command flakes' profile add ${FLAKE}`,
	flakeUpdate: 'nix flake update phyle',
	run: 'phyle',
	devShell: 'nix develop',
	devBuild: 'npm ci\nnpm run tauri dev',
};

export const snippet = {
	nixConf: 'experimental-features = nix-command flakes',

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
