viz_opt = get_option('viz')
cargo = find_program('cargo', required: viz_opt)

if cargo.found() and not viz_opt.disabled()
  is_release = get_option('buildtype') in ['release', 'debugoptimized']
  profile_dir = is_release ? 'release' : 'debug'
  cargo_profile_flag = is_release ? '--release' : ''

  # Delegate full Rust dependency tracking (all crates, Cargo.lock, and
  # include_str! assets such as gels_data.json) to Cargo itself.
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
      'cargo build --manifest-path "$1" --target-dir "$2" -p viz-app $3 && (cmp -s "$2/$4/olc-viz" "$5" || cp "$2/$4/olc-viz" "$5")',
      '_',
      meson.current_source_dir() / 'Cargo.toml',
      meson.current_build_dir() / 'target',
      cargo_profile_flag,
      profile_dir,
      '@OUTPUT@',
    ],
  )
endif
