{
  pkgs,
  lib,
  self,
}:
lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
  nixos = pkgs.testers.runNixOSTest (import ./test.nix { inherit self; });
}
