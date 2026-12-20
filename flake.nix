{
  description = "Phyle, a dual-pane file manager for Linux";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: {
        phyle = pkgs.callPackage ./nix/package.nix { };
        phyle-disk = pkgs.callPackage ./nix/package.nix { disk = true; };
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.phyle;
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.phyle ];
          packages = with pkgs; [
            cargo-tauri
            clippy
            rustfmt
            rust-analyzer
          ];
          # WebKitGTK's DMA-BUF renderer misbehaves on some GPUs in dev builds.
          WEBKIT_DISABLE_DMABUF_RENDERER = "1";
          # The new UI's component tests run in Playwright's WebKit. Its own
          # downloads don't run on NixOS, so they come from nixpkgs, which is
          # why package.json pins playwright to nixpkgs' version.
          PLAYWRIGHT_BROWSERS_PATH = "${pkgs.playwright-driver.browsers}";
          PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "1";
          # Where the SMB tests find Samba, as in the Nix build.
          inherit (self.packages.${pkgs.stdenv.hostPlatform.system}.phyle.passthru.smbTests)
            PHYLE_TEST_SAMBA
            PHYLE_TEST_UID_WRAPPER
            PHYLE_TEST_NSS_WRAPPER
            ;
        };
      });

      # Building the package also runs its Rust tests.
      checks = forAllSystems (pkgs: {
        phyle = self.packages.${pkgs.stdenv.hostPlatform.system}.phyle;
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
