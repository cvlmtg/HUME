;;; core:lsp-install/lock.scm — see README.md.

;;; See docs/architecture.md's "Install lock".
(define (lsp-install/lock-path)
  (path-join (lsp-install/servers-dir) ".install-lock"))

(define (lsp-install/with-lock! what thunk)
  (guard (err (#t (log! 'error (string-append "LSP: " what " failed: " (error-text err))) #f))
    (make-dir! (lsp-install/servers-dir))
    (or (call-with-file-lock (lsp-install/lock-path) (lambda () (thunk) #t))
        (error "another install/uninstall is already in progress"))))
