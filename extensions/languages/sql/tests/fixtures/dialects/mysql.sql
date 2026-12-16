-- MySQL 8: valid statements. The analyser must report nothing here.
CREATE TABLE IF NOT EXISTS `orders` (
    `id` INT UNSIGNED NOT NULL AUTO_INCREMENT,
    `note` VARCHAR(100) DEFAULT 'it\'s' COMMENT "double quoted string",
    PRIMARY KEY (`id`)
) ENGINE = InnoDB DEFAULT CHARSET = utf8mb4;

# A hash comment.
SELECT 1--1 AS minus_minus, 'a\\' AS backslash, "x\"y" AS dq;

DELIMITER $$
CREATE PROCEDURE add_order(IN n VARCHAR(100))
BEGIN
    DECLARE done INT DEFAULT 0;
    IF n IS NULL THEN
        SET done = 1;
    END IF;
    WHILE done < 3 DO
        SET done = done + 1;
    END WHILE;
    INSERT INTO `orders` (`note`) VALUES (n);
END$$
DELIMITER ;

CALL add_order('x');
SELECT `id`, @rownum := @rownum + 1 FROM `orders` LIMIT 10 OFFSET 2;
INSERT INTO orders (note) VALUES ('y') ON DUPLICATE KEY UPDATE note = VALUES(note);
