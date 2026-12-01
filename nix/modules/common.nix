{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib) mkOption types;

  cfg = config.services.mnemosyne;
in
{
  options.services.mnemosyne = {
    enable = lib.mkEnableOption "mnemosyned, the server that holds one memory for every agent";

    package = mkOption {
      type = types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "mnemosyne.packages.\${system}.default";
      description = "The mnemosyne package to run.";
    };

    address = mkOption {
      type = types.str;
      default = "127.0.0.1";
      example = "0.0.0.0";
      description = ''
        Address to listen on. mnemosyned speaks plain http with no authentication yet, so
        listen only where every client is trusted, such as a tailnet, or put a proxy that
        terminates TLS and authenticates in front of it.
      '';
    };

    port = mkOption {
      type = types.port;
      default = 45732;
      description = "Port to listen on, and the one `mnem` reaches by default.";
    };

    openFirewall = mkOption {
      type = types.bool;
      default = false;
      description = "Open the port in the firewall, so agents on other machines reach it.";
    };

    leaseSeconds = mkOption {
      type = types.ints.unsigned;
      default = 120;
      description = ''
        How long a compression handed to one agent is kept from the others. A summary is
        accepted from anyone at any time; the lease only keeps parallel agents from writing
        the same one twice.
      '';
    };

    arguments = mkOption {
      type = types.listOf types.str;
      internal = true;
      readOnly = true;
      description = "Arguments the service passes to mnemosyned, built from the options above.";
    };
  };

  config.services.mnemosyne.arguments = [
    "--listen"
    (
      if lib.hasInfix ":" cfg.address then
        "[${cfg.address}]:${toString cfg.port}"
      else
        "${cfg.address}:${toString cfg.port}"
    )
    "--lease-seconds"
    (toString cfg.leaseSeconds)
  ];
}
