;;; core:lsp-install/source-catalog.scm — see README.md.

(define (lsp-install/source name)
  (lsp-install/read-record "sources" name))

(define (lsp-install/source-names)
  (stems-with-suffix (lsp-install/data-path "sources") ".scm"))
