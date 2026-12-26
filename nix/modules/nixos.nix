{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.mnemosyne;

  # systemd hands each file to the service as a credential, under its name here
  credentials = lib.filterAttrs (_: file: file != null) {
    tokens = cfg.tokensFile;
    password-hash = cfg.passwordHashFile;
  };
  flags = {
    tokens = "--tokens-file";
    password-hash = "--password-hash-file";
  };

  # the socket answers any local user, so the sandbox needs only to start after tailscaled
  tailscale = lib.optional config.services.tailscale.enable "tailscaled.service";
in
{
  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.access == "tailnet" || credentials != { };
        message = ''
          services.mnemosyne.access = "${cfg.access}" lets callers in by token or password; set
          services.mnemosyne.tokensFile, services.mnemosyne.passwordHashFile or both.
        '';
      }
      {
        assertion = cfg.publicUrl != null -> cfg.tailnetUrl != null && lib.hasPrefix "tailnet" cfg.access;
        message = ''
          services.mnemosyne.publicUrl lets others in by the word of a tailnet node: set
          services.mnemosyne.tailnetUrl to where nodes reach the server, and an access that
          lets them in, "tailnet" or "tailnet-or-password".
        '';
      }
      {
        assertion = cfg.mcpUrl != null -> cfg.publicUrl != null;
        message = "services.mnemosyne.mcpUrl needs services.mnemosyne.publicUrl.";
      }
    ];

    networking.firewall.allowedTCPPorts = lib.optional cfg.openFirewall cfg.port;

    systemd.services.mnemosyne = {
      description = "One memory for every agent on every machine";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ] ++ tailscale;
      after = [ "network-online.target" ] ++ tailscale;

      environment = lib.optionalAttrs (cfg.timeZone != null) {
        TZ = cfg.timeZone;
        TZDIR = "${pkgs.tzdata}/share/zoneinfo";
      };

      serviceConfig = {
        ExecStart = lib.escapeShellArgs (
          [ (lib.getExe' cfg.package "mnemosyned") ]
          ++ cfg.arguments
          ++ [
            "--database"
            "%S/mnemosyne/memory.sqlite"
          ]
          ++ lib.concatLists (
            lib.mapAttrsToList (name: _: [
              flags.${name}
              "%d/${name}"
            ]) credentials
          )
        );
        LoadCredential = lib.mapAttrsToList (name: file: "${name}:${file}") credentials;
        Restart = "on-failure";
        RestartSec = "5s";
        # a connection takes one. systemd's 1024 are gone with that many slow strangers, and then
        # nobody else gets in either
        LimitNOFILE = 65536;

        DynamicUser = true;
        StateDirectory = "mnemosyne";
        StateDirectoryMode = "0700";
        UMask = "0077";

        CapabilityBoundingSet = "";
        DevicePolicy = "closed";
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        PrivateUsers = true;
        ProcSubset = "pid";
        ProtectClock = true;
        ProtectControlGroups = true;
        ProtectHome = true;
        ProtectHostname = true;
        ProtectKernelLogs = true;
        ProtectKernelModules = true;
        ProtectKernelTunables = true;
        ProtectProc = "invisible";
        ProtectSystem = "strict";
        RemoveIPC = true;
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX"
        ];
        RestrictNamespaces = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [
          "@system-service"
          "~@privileged"
          "~@resources"
        ];
      };
    };
  };
}
