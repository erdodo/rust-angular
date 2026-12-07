# rust-angular

A local Rust server for Angular CLI workspaces. Rust serves the last successful build from disk, watches source directories declared in `angular.json`, and tells the browser to reload over WebSocket after each successful build. Angular CLI and Node still perform compilation.

## Run

Install Rust/Cargo and a Node.js version supported by your Angular workspace. Install dependencies inside your Angular workspace before starting.

**macOS / Linux**

```sh
./run.sh "/path/to/angular-workspace"
```

**Windows PowerShell**

```powershell
.\run.ps1 "C:\Projects\my-angular-workspace"
```

The first run compiles the Rust executable. Open http://localhost:4200 after the initial Angular build finishes. Stop with Ctrl+C.

## Projects and configurations

The single Angular application is selected automatically. In a workspace with multiple applications, specify `--project`. The launcher picks `development` when that build configuration exists and otherwise uses the project's Angular CLI build default. Pass a **build** configuration name with `--configuration`. If starting from an `ng serve` profile, check its `buildTarget` for the corresponding build configuration.

```sh
./run.sh "/path/to/angular-workspace" --project my-app --configuration development
```

Use `--initial-dist "/path/to/existing/build"` to start serving a matching prebuilt output immediately. The directory can contain `index.html` directly or under `browser/`. Use `--port 4201` for a second local instance. Both launchers accept the same options.

## Scope

The server supports static, client-rendered builds with an SPA fallback. Source changes trigger a fresh Angular build using one worker. Failed builds leave the previous successful output in place. Runtime SSR, `ng serve` API proxy configuration, and HMR are outside the current scope. Reloads replace the browser page. The optional `template-probe` binary is a standalone experiment for a narrow text interpolation and is independent of the server.
