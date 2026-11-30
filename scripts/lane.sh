# Platform lane settings shared by the reference and oracle scripts.
# Each lane has its own reference/ tree; Linux keeps it in a Docker volume.
# shellcheck shell=bash
# The variables are read by the scripts that source this file.
# shellcheck disable=SC2034

case "$(uname -s)" in
    Darwin)
        lane=macos
        hints=hints/macos.500
        # macos.500 leaves date.o out of libnh.a, so the oracle build adds it.
        # NHUUID uses Foundation.
        oracle_objects=(date.o)
        oracle_link=(-lncurses -framework Foundation -lm)
        ;;
    Linux)
        lane=linux
        hints=hints/linux.500
        # linux.500 already puts date.o in libnh.a.
        oracle_objects=()
        oracle_link=(-lncurses -luuid -lm)
        ;;
    *)
        printf 'error: unsupported platform: %s\n' "$(uname -s)" >&2
        exit 1
        ;;
esac
readonly lane hints oracle_objects oracle_link
