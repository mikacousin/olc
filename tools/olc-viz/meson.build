viz_opt = get_option('viz')
cargo = find_program('cargo', required: viz_opt)

if cargo.found() and not viz_opt.disabled()
  buildtype = get_option('buildtype')
  if buildtype == 'release'
    profile_dir = 'release'
    cargo_profile_flag = '--release'
  elif buildtype == 'debugoptimized'
    profile_dir = 'dev-opt'
    cargo_profile_flag = '--profile dev-opt'
  else
    profile_dir = 'debug'
    cargo_profile_flag = ''
  endif

  # Delegate full Rust dependency tracking (all crates, Cargo.lock, and
  # include_str! assets such as gels_data.json) to Cargo itself.
  # Skip re-running Cargo when invoked as root via `sudo ninja install` if the
  # binary is already built, avoiding root-owned target/ files and double builds.
  custom_target(
    'olc-viz',
    output: 'olc-viz',
    build_by_default: true,
    build_always_stale: true,
    console: true,
    install: true,
    install_dir: get_option('bindir'),
    command: [
      'sh',
      '-c',
      'if [ "$(id -u)" = "0" ] && [ -f "$5" ]; then exit 0; fi; OLC_VERSION="$6" cargo build --manifest-path "$1" --target-dir "$2" -p viz-app $3 && (cmp -s "$2/$4/olc-viz" "$5" || cp "$2/$4/olc-viz" "$5")',
      '_',
      meson.project_source_root() / 'Cargo.toml',
      meson.current_build_dir() / 'target',
      cargo_profile_flag,
      profile_dir,
      '@OUTPUT@',
      meson.project_version(),
    ],
  )
endif
