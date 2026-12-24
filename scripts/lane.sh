# Platform lane settings shared by the reference and oracle scripts.
# Each lane has its own reference/ tree; Linux keeps it in a Docker volume.
# shellcheck shell=bash
# The variables are read by the scripts that source this file.
# shellcheck disable=SC2034

case "$(uname -s)" in
    Darwin)
        lane=macos
        hints=hints/macOS.501
        # NHUUID uses Foundation.
        oracle_link=(-lncurses -framework Foundation -lm)
        ;;
    Linux)
        lane=linux
        hints=hints/linux.501
        oracle_link=(-lncurses -luuid -lm)
        ;;
    *)
        printf 'error: unsupported platform: %s\n' "$(uname -s)" >&2
        exit 1
        ;;
esac
readonly lane hints oracle_link
