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

    dashboard = mkOption {
      type = types.nullOr types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.web;
      defaultText = lib.literalExpression "mnemosyne.packages.\${system}.web";
      description = "The built dashboard to serve at `/`, or null for none.";
    };

    addresses = mkOption {
      type = types.listOf types.str;
      default = [ "127.0.0.1" ];
      example = [
        "100.101.102.103"
        "127.0.0.1"
      ];
      description = ''
        Addresses to listen on, all on `port`: say, this machine's tailnet address for agents
        and loopback for a proxy in front of it. Each speaks plain http, and with `certificate`
        https on the same port.
      '';
    };

    certificate = mkOption {
      type = types.nullOr (
        types.submodule {
          options = {
            cert = mkOption {
              type = types.str;
              description = "The certificate and its chain, as a PEM file.";
            };
            key = mkOption {
              type = types.str;
              description = "The certificate's private key, as a PEM file.";
            };
          };
        }
      );
      default = null;
      example = {
        cert = "/var/lib/acme/memory.example.com/fullchain.pem";
        key = "/var/lib/acme/memory.example.com/key.pem";
      };
      description = ''
        The TLS certificate to serve. mnemosyned reads both files itself, so its user must be
        able to, and reads them again when they change.
      '';
    };

    proxies = mkOption {
      type = types.listOf types.str;
      default = [ ];
      example = [ "127.0.0.1" ];
      description = ''
        Addresses of the reverse proxies to believe about who calls. Whoever one of them puts
        last in `X-Forwarded-For` is the caller, and is on the tailnet if that address is. A
        program that runs where such a proxy does can say it is anyone.
      '';
    };

    publicUrl = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "https://memory.example.com";
      description = ''
        The dashboard's public address. With it, a browser or an app off the tailnet gets in
        once someone on the tailnet lets it: a browser to read for a week, an app to use one
        memory over MCP. Needs `tailnetUrl`, and an `access` that lets the tailnet in.
      '';
    };

    mcpUrl = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "https://mcp.example.com";
      description = "The public address apps use for MCP, when it is not `publicUrl`.";
    };

    tailnetUrl = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "https://oracle.tail1234.ts.net:45732";
      description = "The address only the tailnet reaches, where others are let in.";
    };

    names = mkOption {
      type = types.listOf types.str;
      default = [ ];
      example = [ "memory.example.com" ];
      description = ''
        Other names tailnet nodes may reach the server by. Its addresses need no mention, and
        over https neither do names under ts.net and those in `publicUrl`, `mcpUrl` and
        `tailnetUrl`. A name given here counts over plain http too.
      '';
    };

    timeZone = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "America/Sao_Paulo";
      description = "The time zone memories are dated in. The machine's own, when null.";
    };

    access = mkOption {
      type = types.enum [
        "tailnet"
        "tailnet-or-password"
        "password"
        "public"
      ];
      default = "password";
      description = ''
        Who may read and write. `tailnet` lets in the tailnet nodes tailscaled names, and no
        one else. `tailnet-or-password` also lets in anyone with a token or a session.
        `password` lets in only a token or a session, and never asks tailscale. `public` lets
        anyone read, and only a token or a session write. A session comes from signing in
        with the password at `/auth/login`.
      '';
    };

    tokensFile = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "/run/agenix/mnemosyne-tokens";
      description = ''
        File of the tokens agents may send, one `name sha256hex` line each; the name is what
        the server records as the source of what the token writes. `mnemosyned token <name>`
        prints a new token and its line. systemd hands the file to the service as a
        credential, so it can stay readable by root alone.
      '';
    };

    passwordHashFile = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "/run/agenix/mnemosyne-password";
      description = ''
        File holding the argon2id PHC string of the password people sign in with, as
        `mnemosyned password-hash` prints it from a password on stdin.
      '';
    };

    tailnetCapability = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "example.com/cap/mnemosyne";
      description = ''
        The app capability the tailnet policy must grant a node toward this one for it to be
        let in as a tailnet node. Without it, every node of the tailnet is.
      '';
    };

    tailscaleSocket = mkOption {
      type = types.str;
      default = "/run/tailscale/tailscaled.sock";
      description = "tailscaled's LocalAPI socket, asked who a tailnet peer is.";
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

  config.services.mnemosyne.arguments =
    lib.concatMap (address: [
      "--listen"
      (
        if lib.hasInfix ":" address then
          "[${address}]:${toString cfg.port}"
        else
          "${address}:${toString cfg.port}"
      )
    ]) cfg.addresses
    ++ [
      "--lease-seconds"
      (toString cfg.leaseSeconds)
      "--access"
      cfg.access
      "--tailscale-socket"
      cfg.tailscaleSocket
    ]
    ++ lib.concatMap (name: [
      "--name"
      name
    ]) cfg.names
    ++ lib.concatMap (proxy: [
      "--proxy"
      proxy
    ]) cfg.proxies
    ++ lib.optionals (cfg.publicUrl != null) [
      "--public-url"
      cfg.publicUrl
      "--tailnet-url"
      cfg.tailnetUrl
    ]
    ++ lib.optionals (cfg.mcpUrl != null) [
      "--mcp-url"
      cfg.mcpUrl
    ]
    ++ lib.optionals (cfg.certificate != null) [
      "--certificate"
      cfg.certificate.cert
      "--certificate-key"
      cfg.certificate.key
    ]
    ++ lib.optionals (cfg.dashboard != null) [
      "--web"
      "${cfg.dashboard}"
    ]
    ++ lib.optionals (cfg.tailnetCapability != null) [
      "--tailnet-capability"
      cfg.tailnetCapability
    ];
}
