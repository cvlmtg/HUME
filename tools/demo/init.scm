;;; HUME demo config, passed with --config by tools/demo/record.sh

(load-plugin! "core:stdlib")
(load-plugin! "core:markdown")
(load-plugin! "core:pickers")
(load-plugin! "core:lsp" #:config (hashmap (make-default-comparator) 'inlay-hints #t))
(load-plugin! "core:undotree")
(load-plugin! "core:git-diff" #:config (hashmap (make-default-comparator) 'branch-style 'icon))

(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")
(set-language-servers! "rust" '("rust-analyzer"))

(declare-plugin! "./demo.scm" #:typed-commands '("demo-toc"))

(configure-statusline!
  '("Position" "custom:git-branch" "FilePath" "Language" "ReadOnly" "DirtyIndicator")
  '()
  '("MacroRecording" "SearchMatches" "Selections" "Diagnostics" "Zoom" "KittyProtocol" "Separator" "Mode"))

;; Both files the demo edits indent with spaces.
(set-option! "indent-style" "soft")
(set-option! "gutter-signs" "always:2")
