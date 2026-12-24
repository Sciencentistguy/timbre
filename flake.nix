{
  description = "A system-wide equaliser for macOS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      system = "aarch64-darwin";
      pkgs = nixpkgs.legacyPackages.${system};
    in
    {
      packages.${system} = {
        default = self.packages.${system}.timbre;
        timbre = pkgs.callPackage ./package.nix { };
      };
      devShells.${system}.default = pkgs.mkShellNoCC {
        packages = with pkgs; [
          cargo
          clippy
          rustc
          rustfmt
        ];
        buildInputs = [ pkgs.libiconv ];
      };
      formatter.${system} = pkgs.nixfmt;
    };
}
