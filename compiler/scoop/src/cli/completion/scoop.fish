# Load with: @DRIVER@ completion fish | source
function __scoop_complete
    set -l words (commandline -opc)
    set -l fields
    for word in $words[2..-1]
        set -a fields w"$word"
    end
    set -l prefix (commandline -ct | string unescape)
    set -l rows (command $words[1] --_complete v1 p"$prefix" s $fields 2>/dev/null)
    test $status -eq 0; and test "$rows[1]" = v1; or return
    for row in $rows[2..-1]
        echo -- "$row"
    end
end
for tool in @DRIVER@ scoopc scoop-pm scoop-link scoop-lsp scoop-pgo
    complete -c $tool -f -k -a '(__scoop_complete)'
end
