#!/usr/bin/env bash
set -euo pipefail

# Compares C and the port on every command-line form that `nethack --usage`
# lists, in reference/tty-playground (just compare-tty sets it up).
#
# The forms that print and exit (--usage and its other names, --version,
# --showpaths and the -s forms of scores) must print the same, but for the
# programs' names, build dates and commits. -s reads a score file with entries
# of several versions, names, roles and races, put in place of the
# playground's own for the run. --version:copy is left out: it would write the
# user's pasteboard.
#
# The forms that start a game run on a terminal through compare-tty.py
# --arguments, which compares screens and bytes after each key.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly playground="$root/reference/tty-playground"
readonly c_game="$root/reference/build/${lane}-NetHack-5.0.1/src/nethack"
readonly port_game="$playground/nethack-rs"

home="$(mktemp -d)"
readonly home
cp "$playground/record" "$home/record.saved"
# shellcheck disable=SC2317,SC2329 # the trap below calls it
restore_record() {
    cp "$home/record.saved" "$playground/record"
    rm -r "${home:?}"
}
trap restore_record EXIT

failed=0

# The output of `$1 ARGUMENTS...` with no terminal, a fresh home and the
# options of compare-tty, with what differs between any two builds masked.
# Both run through the same link, so that they have the same name.
mkdir "$home/bin"
run() {
    ln -sfn "$1" "$home/bin/nethack"
    shift
    (cd "$playground" && env -i HOME="$home" USER=tty1 PATH=/usr/bin:/bin LANG=C \
        TERM=xterm-256color "$home/bin/nethack" "$@" 2>&1) |
        sed -E -e 's/[A-Z][a-z]{2} [ 0-9][0-9] [0-9]{4} [0-9:]{8}/DATE/g' \
            -e 's/\([0-9a-f]{40}\)/(COMMIT)/g' -e 's/[0-9a-f]{40}/COMMIT/g'
}

printed() {
    local c port
    c="$(run "$c_game" "$@")"
    port="$(run "$port_game" "$@")"
    if [[ $c == "$port" ]]; then
        printf 'same: %s\n' "$*"
    else
        printf 'differs: %s\n' "$*"
        diff <(printf '%s\n' "$c") <(printf '%s\n' "$port") | head -20 || true
        failed=1
    fi
}

printf 'OPTIONS=!tutorial,!splash_screen,!legacy,!autopickup,suppress_alert:5.0.0\n' \
    >"$home/.nethackrc"
cat >"$playground/record" <<'EOF'
5.0.1 1520 0 3 5 0 31 0 20261210 20261210 501 Val Hum Fem Neu alice,killed by a jackal
5.0.1 840 0 2 2 0 16 0 20261211 20261211 501 Wiz Elf Mal Cha bob,killed by a newt
5.0.1 230 0 1 1 9 14 0 20261212 20261212 501 Arc Dwa Fem Law carol,escaped
4.0.0 3000 0 4 6 0 40 0 20201212 20201212 501 Sam Hum Mal Law dave,killed by a soldier ant
5.0.1 120 0 1 1 0 12 0 20261213 20261213 501 Pri Elf Fem Cha tty1,killed by a grid bug
5.0.1 60 0 1 1 14 14 0 20261214 20261214 501 Val Dwa Fem Law tty1,quit
EOF

for arguments in "--usage" "--help" "-?" "?" "--version" "--version:show" \
    "--version:dump" "--showpaths" "-s" "--scores" "-s -v" "-s all" "-s alice" \
    "-s -u bob" "-salice" "-s alice carol" "-s -p Val" "-s -r Elf" "-s -p Val -r Elf" \
    "-s -v all" "-d $playground -s" "--directory:$playground -s all"; do
    # shellcheck disable=SC2086 # each is a list of arguments
    printed $arguments
done

# The forms that play, each in its own session of a few keys.
session=200
play() {
    session=$((session + 1))
    local result
    if result="$("$root/scripts/compare-tty.py" --bytes --keys 40 --arguments="$1" "$session")"; then
        printf 'same: play %s\n' "$1"
    else
        printf 'differs: play %s\n%s\n' "$1" "$result"
        failed=1
    fi
}
printf 'OPTIONS=!tutorial,!splash_screen,!legacy,!autopickup,suppress_alert:5.0.0\n' \
    >"$home/rc-file"
printf 'OPTIONS=number_pad:1,color:false\n' >>"$home/rc-file"
for arguments in "" "-u{name} -X" "-u{name} -D" "-u{name}-Bar-Hum-Mal-Neu" "-u {name}-Wiz" \
    "-u{name}-sam-hum-fem" "-u{name} -p Val -r Dwa" "-u{name} -pPri -rElf -@" "-u{name} -@" \
    "-u{name} -A" "-u{name} -Bar" "-u{name} -Cavewoman" "-u{name} -Ran" "-u{name} -V" \
    "-u{name} -Wiz" "-u{name} -DECgraphics" "-u{name} -ibm" "-u{name} -wtty" \
    "-u{name} --windowtype:tty" "-u{name} --windowtype tty" "-u{name} -w tty" "-u{name} -n" \
    "-u{name} --nethackrc:$home/rc-file" "-u{name} --no-nethackrc" "-u{name} -no-nethackrc" "-d $playground -u{name}" \
    "--directory:$playground -u{name}"; do
    play "$arguments"
done
exit "$failed"
