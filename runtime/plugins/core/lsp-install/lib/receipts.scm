;;; core:lsp-install/receipts.scm — see README.md.

(define (lsp-install/servers-dir) (path-join (data-dir) "servers"))
(define (lsp-install/server-dir name) (path-join (lsp-install/servers-dir) name))
(define (lsp-install/receipt-path folder) (path-join folder "receipt.scm"))

;; Install folders: see docs/architecture.md's "Install folders and receipts".

(define (lsp-install/install-number entry)
  (let ((n (string->number entry)))
    (and (integer? n) (>= n 0) (equal? (number->string n) entry) n)))

;;; `name`'s install numbers, oldest first.
(define (lsp-install/installs name)
  (let ((dir (lsp-install/server-dir name)))
    (if (file-exists? dir)
        (list-sort < (filter number? (map lsp-install/install-number (dir-entries dir))))
        '())))

;;; `(folder . receipt)` for `name`'s current install, its newest install folder with a
;;; readable receipt, or #f.
(define (lsp-install/current-install name)
  (let loop ((installs (reverse (lsp-install/installs name))))
    (and (pair? installs)
         (let* ((folder  (path-join (lsp-install/server-dir name) (number->string (car installs))))
                (receipt (guard (err (#t #f))
                           (read-data-file (lsp-install/receipt-path folder)))))
           (if receipt
               (cons folder receipt)
               (loop (cdr installs)))))))

;;; A path for `name`'s next install folder, numbered after every other.
(define (lsp-install/new-install-folder name)
  (let ((installs (lsp-install/installs name)))
    (path-join (lsp-install/server-dir name)
               (number->string
                 (if (null? installs) 1 (+ 1 (last installs)))))))

(define (lsp-install/read-receipt name)
  (let ((current (lsp-install/current-install name)))
    (and current (cdr current))))

(define (lsp-install/receipt-bin receipt) (lsp-install/ref receipt 'bin))
(define (lsp-install/receipt-version receipt) (lsp-install/ref receipt 'version))

(define (lsp-install/receipt-env-dirs receipt)
  (let ((field (assoc 'env-dirs receipt)))
    (if field (cdr field) '())))

(define (lsp-install/replace-all s from to)
  (string-join (string-split s from) to))

(define (lsp-install/scheme-quote s)
  (string-append "\""
                 (lsp-install/replace-all (lsp-install/replace-all s "\\" "\\\\") "\"" "\\\"")
                 "\""))

(define (lsp-install/write-receipt! folder name version bin env-dirs)
  (write-file! (lsp-install/receipt-path folder)
    (string-append "((name . " (lsp-install/scheme-quote name) ")"
                   " (version . " (lsp-install/scheme-quote version) ")"
                   " (bin . " (lsp-install/scheme-quote bin) ")"
                   " (env-dirs"
                   (apply string-append
                          (map (lambda (entry)
                                 (string-append " (" (lsp-install/scheme-quote (car entry))
                                                " . " (lsp-install/scheme-quote (cdr entry)) ")"))
                               env-dirs))
                   "))")))

;;; Builds `name`'s next install with `(build folder)`, which answers `(bin . env-dirs)`,
;;; commits it under `version` and answers the installed binary's path.
(define (lsp-install/build-new-install! name version build)
  (let* ((dir       (lsp-install/server-dir name))
         (folder    (lsp-install/new-install-folder name))
         (installed
           (guard (err (#t (guard (delete-err (#t (log! 'error (string-append "LSP: could not delete the failed install in "
                                               folder ": " (error-text delete-err)))))
                 (remove-dir! folder)
                 (when (and (file-exists? dir) (null? (dir-entries dir)))
                   (remove-dir! dir)))
               (raise err)))
             (make-dir! folder)
             (let ((installed (build folder)))
               (lsp-install/write-receipt! folder name version (car installed) (cdr installed))
               installed))))
    (for-each
      (lambda (entry)
        (let ((path (path-join dir entry)))
          (unless (equal? path folder)
            (guard (err (#t (log! 'warning (string-append "LSP: " name " is installed, but " path
                                              " could not be deleted, the next :lsp-install of "
                                              name " tries again: " (error-text err)))))
              (if (dir? path)
                  (remove-dir! path)
                  (delete-file path))))))
      (dir-entries dir))
    (path-join folder (car installed))))
