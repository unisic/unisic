#!/usr/bin/env bash
# Runs resources/completions/unisic.bash against the real `unisic --help`,
# after unisic/tests/bash-completion.sh. tests/cli.rs runs it.
# Usage: bash-completion.sh <unisic binary> <unisic.bash>
set -u
binary=$1
source "$2"
# compopt only works inside a real completion; the PATH case calls it to get
# Bash's filename completion, so the stub records what it was asked for.
compopt_args=
compopt() { compopt_args="$*"; }

fails=0
check()
{
    local expected=$1
    shift
    COMP_WORDS=(unisic "$@")
    COMP_CWORD=$#
    COMPREPLY=()
    compopt_args=
    _unisic "$binary"
    local got="${COMPREPLY[*]-}"
    if [[ $got != "$expected" ]]; then
        printf 'FAIL: unisic %s\n  expected: %s\n  got:      %s\n' "$*" "$expected" "$got"
        fails=$((fails + 1))
    fi
}

# Same as check, then the compopt call: "-o default" for a PATH value, none
# for anything else.
check_compopt()
{
    local want=$1
    shift
    check '' "$@"
    if [[ $compopt_args != "$want" ]]; then
        printf 'FAIL: unisic %s\n  expected compopt: %s\n  got:              %s\n' "$*" "$want" "$compopt_args"
        fails=$((fails + 1))
    fi
}

all=$("$binary" --help | grep -oE '^ +--[a-z][a-z-]*' | tr -d ' ' | tr '\n' ' ')
all=${all% }
[[ $all == *--fullscreen*--version* ]] || { echo "FAIL: --help lists no options"; exit 1; }

check "$all" ''
check '--region --recapture --record' --re
check "$all" --region ''
check 'png jpg webp gif' --format ''
check 'webp' --format w
check 'png jpg webp gif' --format =
check 'webp' --format = w
check_compopt '' --delay ''
check_compopt '-o default' --output ''
check_compopt '-o default' --output = ''
check_compopt '' --hotkey ''
check_compopt '-o default' --export-settings ''
check_compopt '-o default' --upload ''

((fails == 0)) && echo "bash completion: all checks passed"
exit $((fails > 0))
