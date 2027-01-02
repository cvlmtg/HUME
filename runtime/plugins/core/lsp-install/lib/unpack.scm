;;; core:lsp-install/unpack.scm — see README.md.

(define lsp-install/chmod-batch 200)

(define (lsp-install/mark-executable! files)
  (unless (or lsp-install/windows? (null? files))
    (let-values (((batch rest) (split-at files (min (length files) lsp-install/chmod-batch))))
      (lsp-install/run-tool! lsp-install/dir "chmod" (cons "755" batch))
      (lsp-install/mark-executable! rest))))
