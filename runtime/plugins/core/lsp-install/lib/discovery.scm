;;; core:lsp-install/discovery.scm — see README.md.

(define *lsp-install-hinted-languages* (hashmap (make-default-comparator)))

(register-hook! 'on-language-set
  (lambda (pane lang)
    (when (and (not (equal? lang "")) (not (hashmap-contains? *lsp-install-hinted-languages* lang)))
      (set! *lsp-install-hinted-languages* (hashmap-set *lsp-install-hinted-languages* lang #t))
      (when (lsp-install/seeded-language? lang)
        (let ((name (lsp-install/primary lang)))
          (when (and (null? (lsp-language-servers lang))
                     (not (lsp-install/read-receipt name))
                     (not (lsp-install/install-blocker name)))
            (log! 'warning (string-append "LSP: language server '" name
                                       "' is available for " lang " — run :lsp-install"))))))))
