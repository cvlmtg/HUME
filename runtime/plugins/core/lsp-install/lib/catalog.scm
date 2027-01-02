;;; core:lsp-install/catalog.scm — see README.md.

(define lsp-install/dir (plugin-dir))

(define (lsp-install/data-path kind)
  (path-join lsp-install/dir "data" kind))

;; `name`'s record in data directory `kind`, or #f when it has no file there.
(define (lsp-install/read-record kind name)
  (let ((path (data-file (lsp-install/data-path kind) name)))
    (and path (read-data-file path))))

(define (lsp-install/ref fields key)
  (cdr (assq key fields)))

;; A field absent from the record is `default`.
(define (lsp-install/ref-or fields key default)
  (let ((entry (assq key fields)))
    (if entry (cdr entry) default)))

(define (lsp-install/registration name)
  (lsp-install/read-record "registrations" name))

(define (lsp-install/seeded-server? name)
  (if (data-file (lsp-install/data-path "registrations") name) #t #f))

(define lsp-install/language-rows
  (read-data-file (path-join lsp-install/dir "data" "language-servers.scm")))

(define lsp-install/language-lists
  (fold (lambda (row table) (hashmap-set table (car row) (lsp-install/ref (cdr row) 'servers)))
        (hash)
        lsp-install/language-rows))

;; A language's server entries, or #f.
(define (lsp-install/language-list lang)
  (and (hashmap-contains? lsp-install/language-lists lang)
       (hashmap-ref lsp-install/language-lists lang)))

(define (lsp-install/seeded-language? lang)
  (hashmap-contains? lsp-install/language-lists lang))

(define (lsp-install/language-names)
  (map car lsp-install/language-rows))

(define (lsp-install/requirement name)
  (lsp-install/read-record "requirements" name))

;; The server `:lsp-install <lang>` installs for a language: its first, or #f.
(define (lsp-install/primary lang)
  (let ((entries (lsp-install/language-list lang)))
    (and entries (car (car entries)))))

;; Each listed server's languages, in name order.
(define (lsp-install/languages-by-server)
  (fold (lambda (row table)
          (fold (lambda (entry table)
                  (hashmap-update/default table (car entry)
                    (lambda (langs) (cons (car row) langs))
                    '()))
                table
                (lsp-install/ref (cdr row) 'servers)))
        (hash)
        (reverse lsp-install/language-rows)))
