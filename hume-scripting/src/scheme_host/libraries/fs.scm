;;; (hume fs) declarations; see libraries/fs.rs.
(import (scheme base) (scheme read) (scheme file))
(export read-data-file)
(begin
  (define (read-data-file path)
    (call-with-input-file path
      (lambda (port)
        (let loop ((forms '()))
          (let ((datum (guard (e ((read-error? e)
                                  (apply error
                                         (string-append path ": " (error-object-message e))
                                         (error-object-irritants e))))
                         (read port))))
            (if (eof-object? datum)
                (if (and (pair? forms) (null? (cdr forms)))
                    (car forms)
                    (error (string-append path ": expected one top-level form, found "
                                          (number->string (length forms)))))
                (loop (cons datum forms)))))))))
