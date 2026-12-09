;;; core:lsp-install/source-catalog.scm — see README.md.

(define (lsp-install/source name)
  (lsp-install/read-record "sources" name))

(define (lsp-install/source-names)
  (data-file-names (lsp-install/data-path "sources")))
