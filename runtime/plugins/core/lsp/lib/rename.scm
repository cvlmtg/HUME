;;; core:lsp/rename.scm — textDocument/rename. See docs/features.md.

(define-command! "lsp/rename" "Rename the symbol under the cursor."
  (lambda (pane)
    (lsp/with-servers pane "rename"
      (lambda (servers)
        (prompt! pane "Rename: "
          (lambda (new-name)
            (when new-name
              (let ((gen (buffer-generation pane)))
                (lsp-request! pane "textDocument/rename"
                  (hashmap-set (lsp-position-params pane) "newName" new-name)
                  (lambda (err res)
                    (cond
                      (err (lsp/report-error! "rename" err))
                      ((eq? res 'null) (log! 'info "Nothing to rename"))
                      (else (apply-workspace-edit! pane res #:expect-generation gen))))
                  #:allow-stale #t))))
          #:prefill (symbol-under-cursor pane)))
      #:feature 'rename-symbol)))
