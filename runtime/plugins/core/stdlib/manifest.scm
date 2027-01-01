;;; core:stdlib/manifest.scm — see README.md.
(declare-plugin! "core:stdlib"
  #:functions '("stdlib/primary-selection"
                "stdlib/all-single-char?" "stdlib/single-selection?" "stdlib/cursor-char-offset"
                "stdlib/git-repo?" "stdlib/git-toplevel"
                "stdlib/network-path?" "stdlib/resolve-path" "stdlib/path-kind"
                "stdlib/split-fragment"
                "stdlib/url?" "stdlib/url-at" "stdlib/open-externally!"
                "stdlib/resolve-lang-arg"
                "stdlib/report-section" "stdlib/show-report!"
                "stdlib/config-boolean" "stdlib/config-string" "stdlib/config-enum"
                "stdlib/config-integer" "stdlib/config-list"
                "stdlib/with-tab" "stdlib/with-vsplit" "stdlib/with-split" "stdlib/picker-keymap"
                "stdlib/split-words" "stdlib/lsp-batch-key" "stdlib/lsp-batch"))
(declare-plugin! "core:stdlib"
  #:entry "files.scm"
  #:functions '("stdlib/list-subdirs" "stdlib/whitespace-words"
                "stdlib/download!" "stdlib/verify-sha256!" "stdlib/find-extractor"
                "stdlib/extract-archive!"))
